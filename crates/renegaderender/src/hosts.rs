// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/hosts.rs
//   Part of: renegaderender - drawing through WebGPU, and showing finished pictures
//
//   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
//   runs on Windows and Linux. All of the console's system software is recreated at a high level,
//   guest code is compiled while it runs, and all graphics go through WebGPU.
//
//   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
//   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
//   let others use a changed version, also over a network, you have to offer them its source code
//   under the same license.
//
//   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
//   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
//   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
//
//   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
//   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
//   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
//
//   SPDX-License-Identifier: AGPL-3.0-only
//
// ==================================================================================================

//! What WebGPU runs on: the interface of the graphics driver, and the graphics card. Both are chosen before the first
//! picture, and only count from then on.

use std::sync::{LazyLock, Mutex, PoisonError};

/// The interfaces of graphics drivers that Renegade knows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Api {
    /// The best one for the system.
    #[default]
    Auto,
    Vulkan,
    Dx12,
    Metal,
    OpenGl,
}

/// What the user wants.
#[derive(Clone, Default)]
struct Wanted {
    api: Api,
    card: Option<String>,
}

static WANTED: Mutex<Wanted> = Mutex::new(Wanted { api: Api::Auto, card: None });

/// Chooses for everything that is opened from now on. A card is known by its name.
pub fn choose(api: Api, card: Option<String>) {
    *WANTED.lock().unwrap_or_else(PoisonError::into_inner) = Wanted { api, card };
}

impl Api {
    pub const ALL: [Api; 5] = [Api::Auto, Api::Vulkan, Api::Dx12, Api::Metal, Api::OpenGl];

    pub fn name(self) -> &'static str {
        match self {
            Api::Auto => "Automatic",
            Api::Vulkan => "Vulkan",
            Api::Dx12 => "DirectX 12",
            Api::Metal => "Metal",
            Api::OpenGl => "OpenGL",
        }
    }

    /// On Windows the best one is Vulkan, whose drivers build shaders themselves. DirectX 12 needs a compiler that can take
    /// a minute for one large shader, so it is only used there if there is nothing else, or if somebody wants it.
    fn backends(self) -> wgpu::Backends {
        match self {
            Api::Auto if cfg!(windows) => wgpu::Backends::VULKAN | wgpu::Backends::DX12,
            Api::Auto => wgpu::Backends::PRIMARY,
            Api::Vulkan => wgpu::Backends::VULKAN,
            Api::Dx12 => wgpu::Backends::DX12,
            Api::Metal => wgpu::Backends::METAL,
            Api::OpenGl => wgpu::Backends::GL,
        }
    }
}

impl From<wgpu::Backend> for Api {
    fn from(backend: wgpu::Backend) -> Api {
        match backend {
            wgpu::Backend::Vulkan => Api::Vulkan,
            wgpu::Backend::Dx12 => Api::Dx12,
            wgpu::Backend::Metal => Api::Metal,
            wgpu::Backend::Gl => Api::OpenGl,
            _ => Api::Auto,
        }
    }
}

/// The interfaces that may be used now, the best one first. `WGPU_BACKEND` chooses another one, as in all programs that
/// use wgpu.
pub fn backends() -> wgpu::Backends {
    let wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner).api;
    wgpu::Backends::from_env().unwrap_or(wanted.backends())
}

fn instance(backends: wgpu::Backends) -> wgpu::Instance {
    let mut options = wgpu::BackendOptions::default();
    if let Some([compiler, signer]) = crate::compilers::find().filter(|_| backends.contains(wgpu::Backends::DX12)) {
        options.dx12.shader_compiler = wgpu::Dx12Compiler::DynamicDxc { dxc_path: compiler, dxil_path: signer };
    }
    wgpu::Instance::new(&wgpu::InstanceDescriptor { backends, backend_options: options, ..Default::default() })
}

/// Programs keep whole buffers in storage and write to it from anywhere, which old interfaces cannot do.
fn is_enough(adapter: &wgpu::Adapter) -> bool {
    let is_real = adapter.get_info().device_type != wgpu::DeviceType::Cpu;
    is_real && adapter.limits().max_storage_buffers_per_shader_stage >= 8
}

/// Keeps the driver of a card in memory for good. Drivers have threads of their own, and one that is still at work when the
/// last user of its driver goes away takes the whole program down.
fn keep(adapter: &wgpu::Adapter) {
    static KEPT: Mutex<Vec<(wgpu::Backend, usize, wgpu::Adapter)>> = Mutex::new(Vec::new());
    let info = adapter.get_info();
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.iter().all(|k| (k.0, k.1) != (info.backend, info.device as usize)) {
        kept.push((info.backend, info.device as usize, adapter.clone()));
    }
}

/// The instance and the card to use, whose driver stays.
pub(crate) async fn open() -> Option<(wgpu::Instance, wgpu::Adapter)> {
    let found = choose_card().await?;
    keep(&found.1);
    Some(found)
}

/// What the user chose may be gone, as after a new card, and then anything will do.
async fn choose_card() -> Option<(wgpu::Instance, wgpu::Adapter)> {
    let wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
    let first = instance(backends());
    if let Some(name) = &wanted.card {
        let all = first.enumerate_adapters(backends());
        if let Some(own) = all.into_iter().find(|a| a.get_info().name == *name && is_enough(a)) {
            return Some((first, own));
        }
        renegadelog::warn!(Gpu, "There is no graphics card \"{name}\" here, so the fastest one is used");
    }
    if let Some(adapter) = first.request_adapter(&options).await {
        return Some((first, adapter));
    }
    if wanted.api == Api::Auto {
        return None;
    }
    renegadelog::warn!(Gpu, "{} does not work here, so the usual interface is used", wanted.api.name());
    let usual = instance(Api::Auto.backends());
    let adapter = usual.request_adapter(&options).await?;
    Some((usual, adapter))
}

/// Everything that can be chosen on this computer: each interface with the names of its cards. Asking takes a moment, so
/// this is only done once.
pub fn available() -> &'static [(Api, Vec<String>)] {
    static ALL: LazyLock<Vec<(Api, Vec<String>)>> = LazyLock::new(|| {
        let mut all: Vec<(Api, Vec<String>)> = Vec::new();
        for adapter in instance(wgpu::Backends::all()).enumerate_adapters(wgpu::Backends::all()).iter().filter(|a| is_enough(a)) {
            keep(adapter);
            let info = adapter.get_info();
            let api = Api::from(info.backend);
            match all.iter_mut().find(|a| a.0 == api) {
                Some((_, names)) if !names.contains(&info.name) => names.push(info.name),
                Some(_) => {}
                None => all.push((api, vec![info.name])),
            }
        }
        all.sort_by_key(|a| Api::ALL.iter().position(|b| *b == a.0));
        all
    });
    &ALL
}

#[test]
fn something_else_is_used_if_a_card_is_gone() {
    choose(Api::Auto, Some("A card that nobody has".into()));
    let any = pollster::block_on(open()).map(|o| o.1.get_info().name);
    choose(Api::Auto, None);
    assert_eq!(any, pollster::block_on(open()).map(|o| o.1.get_info().name));
}
