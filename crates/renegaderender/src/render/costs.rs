// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/costs.rs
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

//! Measures how long the pipelines of a real program take, from its shader cache in `RENEGADE_SHADERS`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use renegademaxwell::shader::Program;

use super::builder::Recipe;
use super::cache::Cache;
use super::*;

/// Makes a program different from all before, or the driver would only look it up.
fn fresh(program: &Program, number: usize) -> Program {
    if std::env::var_os("RENEGADE_SAME").is_some() {
        return program.clone();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let mut program = program.clone();
    let salt = format!("if (u.ids.x == {}u) {{ discard; }}\n", (now ^ number as u32 * 7919) | 1 << 31);
    if let Some(at) = program.wgsl.find("fkeep();") {
        program.wgsl.insert_str(at, &salt);
    } else if let Some(at) = program.wgsl.find("fn compute(").and_then(|at| Some(at + program.wgsl[at..].find('{')? + 1)) {
        // Jobs have nothing to discard, but can leave.
        program.wgsl.insert_str(at, &salt.replace("discard", "return"));
    }
    program
}

#[test]
#[ignore = "needs a shader cache"]
fn costs() {
    let Some(file) = std::env::var_os("RENEGADE_SHADERS") else { return };
    let copy = std::env::temp_dir().join(format!("renegade-costs-{}", std::process::id()));
    std::fs::copy(Path::new(&file), &copy).unwrap();
    let (_, known) = Cache::open(&copy);
    let (device, _) = pollster::block_on(crate::open()).unwrap();
    let format = wgpu::TextureFormat::Depth32FloatStencil8;
    let own = std::env::var_os("RENEGADE_FINISHED").map(PathBuf::from);
    let finished = super::finished::Finished::open(&device, own.as_deref());
    let one = |number: usize| {
        let (program, recipe) = &known[number];
        let program = fresh(program, number);
        let start = Instant::now();
        let module = naga_time(&device, &program);
        match recipe {
            Recipe::Draw(recipe) => {
                let layout = layouts::layout(&device, &program, wgpu::ShaderStages::VERTEX_FRAGMENT);
                let modules = ready::Modules::from_text(&device, &program);
                create_pipeline(&device, &program, recipe, format, layout.as_ref(), finished.cache.as_ref(), &modules);
            }
            Recipe::Job => {
                let layout = layouts::layout(&device, &program, wgpu::ShaderStages::COMPUTE);
                let modules = ready::Modules::from_text(&device, &program);
                builder::create_job(&device, layout.as_ref(), finished.cache.as_ref(), &modules);
            }
        }
        finished.add();
        (start.elapsed().as_secs_f32() * 1000.0 - module, module, program.wgsl.len(), number)
    };
    let threads: usize = std::env::var("RENEGADE_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4);
    let (next, start) = (AtomicUsize::new(0), Instant::now());
    let mut all: Vec<_> = std::thread::scope(|scope| {
        let work = || {
            let mut own = Vec::new();
            while let Some(number) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|&n| n < known.len()) {
                own.push(one(number));
            }
            own
        };
        let running: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        running.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let total = start.elapsed().as_secs_f32();
    let (whole, module) = (all.iter().map(|a| a.0).sum::<f32>(), all.iter().map(|a| a.1).sum::<f32>());
    println!("{} pipelines in {total:.1} s with {threads} threads: {whole:.0} ms, of which {module:.0} for reading", all.len());
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (took, module, size, number) in all.iter().take(12) {
        println!("  {took:.0} ms, reading {module:.0}, {size} bytes, number {number}");
        if let Some(folder) = std::env::var_os("RENEGADE_WGSL") {
            std::fs::write(Path::new(&folder).join(format!("{number}.wgsl")), &known[*number].0.wgsl).unwrap();
        }
    }
    finished.keep(1);
    std::fs::remove_file(copy).unwrap();
}

/// Only parsing and checking.
fn naga_time(device: &wgpu::Device, program: &Program) -> f32 {
    let start = Instant::now();
    let _module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cost"),
        source: wgpu::ShaderSource::Wgsl(program.wgsl.as_str().into()),
    });
    start.elapsed().as_secs_f32() * 1000.0
}
