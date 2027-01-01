// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/app.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! The one window: the launcher, and the program that runs, with its menu. The console has a thread of its own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gilrs::Button;
use renegadekernel::{Controller, End, EngineKind, Frame, Motion, Question, Touch, Vibration, SCREEN};
use renegaderender::{building, texture_of, wgpu, Frames, Gpu, Method, Presenter};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Icon, Window, WindowId};

mod dialogs;

use crate::awake;
use crate::imports;
use crate::input::{Control, Pads};
use crate::players::{self, Still};
use crate::rumble::{Quiet, STRENGTH};
use crate::launch::{describe, fetch, report, Launcher, Monitor, Speed};
use crate::library::{self, Program};
use crate::lossless;
use crate::states::{Slot, Step};
use crate::settings::{Saved, Smoothing};
use crate::sound::{Sound, VOLUME};
use crate::ui::controls::Held;
use crate::ui::keyboard::Keyboard;
use crate::ui::github;
use crate::ui::logo::{self, Logo};
use crate::ui::menu::{show_speed, Menu, Message, Wish};
use crate::ui::notices::Notices;
use crate::ui::scene::Scene;
use crate::ui::shaders;
use crate::ui::shell::{Action, Page, Shell};
use crate::ui::steer::Steer;
use crate::ui::Gui;
use crate::{data, extras, figures, mods, png};

/// How often the console looks at the controller and hands over frames.
const SLICE: Duration = Duration::from_millis(4);

/// What to run at once, instead of showing the library.
pub struct Direct {
    pub path: PathBuf,
    pub card: Option<PathBuf>,
}

pub struct Options {
    pub direct: Option<Direct>,
    pub engine: EngineKind,
    pub sound: Option<Sound>,
}

/// What comes from other threads. Games are numbered, as an old one can still tell something.
enum Event {
    Frame(u32),
    /// It wants a text, or does not any more.
    Question(u32),
    /// The same for other screens of the system.
    Screen(u32),
    /// Something for the corner.
    Notice(u32),
    Web(u32, crate::web::Told),
    /// Something for the user to read.
    Told(u32),
    Ended(u32, Result<(End, String), String>),
    /// A gamepad changed, and maybe this button was pressed.
    Pad(Option<Button>),
    Found(Vec<Program>),
    Quit,
    Folder(PathBuf),
    /// A save for this program was chosen.
    Save(u64, PathBuf),
    /// Something that took a while is done.
    SaveIsDone(String),
    /// The user's own frame generation is ready, or does not work.
    Lossless,
    /// The program changed the Miis, which are these now.
    Miis(Vec<renegadekernel::Mii>),
    /// A picture for the account with this number.
    Picture(String, PathBuf),
}

/// What the console and the window exchange.
#[derive(Default)]
struct Link {
    frame: Mutex<Option<Frame>>,
    controller: Mutex<Controller>,
    /// Of the players after the first one.
    others: Mutex<Vec<Controller>>,
    speed: Mutex<Speed>,
    /// How many shaders of how many are ready, before it starts.
    shaders: Mutex<(usize, usize)>,
    /// The text that the program wants, and what was typed.
    question: Mutex<Option<Question>>,
    answer: Mutex<Option<Option<String>>>,
    screens: dialogs::Screens,
    /// What to do with the saved moment, and what came of it.
    step: Mutex<Option<Step>>,
    told: Mutex<Option<String>>,
    paused: AtomicBool,
    restart: AtomicBool,
    quit: AtomicBool,
}

struct Game {
    number: u32,
    link: Arc<Link>,
    path: PathBuf,
    title: String,
    start: Instant,
    /// The last picture, for saving it.
    frame: Option<Frame>,
    has_menu: bool,
    keyboard: Option<Keyboard>,
    open: dialogs::Open,
    /// The buttons that closed something are still held, and the program must not see them.
    is_hushed: bool,
}

/// Shows the window until it closes. Fails if a program that was asked for did not end well.
pub fn run(saved: Saved, options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoop::<Event>::with_user_event().build()?;
    renegaderender::choose(saved.settings.api, saved.settings.card.clone());
    let gpu = pollster::block_on(Gpu::open()).ok_or("There is no usable GPU")?;
    let mut app = App {
        proxy: events.create_proxy(),
        gpu,
        saved,
        options,
        screen: None,
        game: None,
        games: 0,
        pads: Pads::default(),
        pad_name: None,
        keys: Vec::new(),
        touches: Vec::new(),
        tilt: None,
        leaving: None,
        steer: Steer::default(),
        is_shaking: false,
        mouse: PhysicalPosition::default(),
        error: None,
        console: None,
    };
    events.run_app(&mut app)?;
    app.wait_for_console();
    app.saved.save();
    match app.error {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}

fn run_console(
    mut launcher: Launcher,
    link: &Link,
    pads: Pads,
    tell: impl Fn(fn(u32) -> Event),
) -> Result<(End, String), Box<dyn std::error::Error>> {
    launcher.prepare(|done, all| {
        *link.shaders.lock().unwrap() = (done, all);
        !link.quit.load(Ordering::Relaxed)
    });
    let mut p = launcher.first()?;
    let mut shown = 0;
    let mut asked = None;
    let mut seen = None;
    let mut monitor = Monitor::default();
    let rumble = Quiet(pads.rumble);
    let crowd = Still(pads.crowd);
    let mut slot = Slot::default();
    loop {
        if link.quit.load(Ordering::Relaxed) {
            monitor.finish();
            return Ok((End::Exited, String::new()));
        }
        if link.restart.swap(false, Ordering::Relaxed) {
            renegadelog::info!(App, "Restarting");
            launcher.miis = p.miis().to_vec();
            launcher.go_home();
            slot.forget();
            (p, shown) = (launcher.first()?, 0);
        }
        if link.paused.load(Ordering::Relaxed) {
            rumble.0.set(Vibration::default());
            crowd.0.shake(&[]);
            std::thread::sleep(SLICE);
            monitor.pause();
            continue;
        }
        let step = link.step.lock().unwrap().take();
        if let Some(step) = step {
            *link.told.lock().unwrap() = Some(slot.take(step, &mut p));
            tell(Event::Told);
            monitor.pause();
        }
        // Everybody only stops for what cannot be done while it runs.
        let end = p.run_visited(SLICE, &mut |p| {
            let mut controller = *link.controller.lock().unwrap();
            // Real sensors, unless someone tilts the console with something else.
            if let Some(motion) = pads.sensors.take().filter(|_| controller.motion == Motion::default()) {
                controller.motion = motion;
            }
            p.set_controller(controller);
            let others = link.others.lock().unwrap().clone();
            p.set_others(&others);
            p.show_keyboard(true);
            if let Some(text) = link.answer.lock().unwrap().take() {
                p.answer_keyboard(text.as_deref());
            }
            if others.is_empty() {
                rumble.0.set(p.vibration());
            } else {
                let rest = (0..others.len()).map(|i| p.vibration_of(i));
                crowd.0.shake(&std::iter::once(p.vibration()).chain(rest).collect::<Vec<_>>());
            }
            let question = p.question().map(|q| q.number);
            if question != asked {
                asked = question;
                *link.question.lock().unwrap() = p.question().cloned();
                tell(Event::Question);
            }
            dialogs::exchange(link, p, &mut seen, &tell);
            monitor.update(p);
            *link.speed.lock().unwrap() = monitor.speed;
            let (frame, count) = p.frame();
            if count != shown {
                shown = count;
                *link.frame.lock().unwrap() = Some(frame.clone());
                tell(Event::Frame);
            }
            let has_step = link.step.lock().unwrap().is_some();
            !(has_step || link.quit.load(Ordering::Relaxed) || link.restart.load(Ordering::Relaxed) || link.paused.load(Ordering::Relaxed))
        });
        if end != End::TimedOut {
            match launcher.after(&p, &end)? {
                Some(next) => {
                    slot.forget();
                    (p, shown) = (next, 0);
                }
                None => {
                    report(&p, &end);
                    monitor.finish();
                    return Ok((end.clone(), describe(&p, &end)));
                }
            }
        }
    }
}

struct Screen {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// A new size that the surface does not have yet.
    resized: bool,
    presenter: Presenter,
    /// Makes pictures between those of the program, which are shown by a presenter of their own.
    frames: Frames,
    made: Presenter,
    /// When the next one of them is due.
    due: Option<Instant>,
    /// The light behind the launcher, and the texture that it is drawn on when it moves.
    scene: Scene,
    backdrop: Option<wgpu::Texture>,
    blit: Presenter,
    last: Instant,
    gui: Gui,
    logo: Logo,
    shell: Shell,
    menu: Menu,
    message: Message,
    notices: Notices,
}

impl Screen {
    fn new(window: Window, gpu: &Gpu, animated: bool) -> Result<Screen, String> {
        let window = Arc::new(window);
        // The same device as the guest's, so that its pictures never leave the GPU.
        let surface = gpu.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the graphics adapter cannot draw in this window")?;
        config.format = config.format.remove_srgb_suffix();
        surface.configure(&gpu.device, &config);
        let gui = Gui::new(&gpu.device, config.format, &window);
        let logo = Logo::new(&gui.context);
        let mut scene = Scene::new(&gpu.device, config.format);
        scene.state().stir();
        Ok(Screen {
            presenter: Presenter::new(&gpu.device, config.format),
            blit: Presenter::new(&gpu.device, config.format),
            made: Presenter::new(&gpu.device, config.format),
            frames: Frames::new(&gpu.device),
            due: None,
            scene,
            backdrop: None,
            last: Instant::now(),
            shell: Shell::new(animated),
            menu: Menu::default(),
            message: Message::default(),
            notices: Notices::default(),
            window,
            surface,
            config,
            resized: false,
            gui,
            logo,
        })
    }

    /// Whether each picture waits for the screen. Not all systems can do without that.
    fn set_vsync(&mut self, waits: bool) {
        let mode = if waits { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.resized = true;
            self.window.request_redraw();
        }
    }

    fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        let most = gpu.device.limits().max_texture_dimension_2d;
        // Minimised windows have no size.
        if width != 0 && height != 0 {
            (self.config.width, self.config.height) = (width.min(most), height.min(most));
            // Many sizes come while someone drags, and only the one that is drawn matters.
            self.resized = true;
            self.window.request_redraw();
        }
    }

    fn target(&mut self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        if std::mem::take(&mut self.resized) {
            self.surface.configure(&gpu.device, &self.config);
        }
        match self.surface.get_current_texture() {
            Ok(target) => Some(target),
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                let size = self.window.inner_size();
                self.resize(gpu, size.width, size.height);
                None
            }
            Err(error) => {
                renegadelog::debug!(Display, "The window gave no picture to draw on: {error}");
                None
            }
        }
    }

    /// The light behind the launcher, which only is drawn anew if it moved.
    fn draw_backdrop(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, animated: bool) {
        let size = [self.config.width, self.config.height];
        let passed = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        let reveal = self.shell.reveal();
        let state = self.scene.state();
        let moves = state.step(passed, animated) || state.reveal != reveal;
        state.reveal = reveal;
        let fits = self.backdrop.as_ref().is_some_and(|b| [b.width(), b.height()] == size);
        if moves || !fits || state.take_change() {
            if !fits {
                self.backdrop = Some(gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("backdrop"),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.config.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                }));
            }
            let backdrop = self.backdrop.as_ref().expect("just made");
            self.scene.draw(&gpu.device, encoder, &backdrop.create_view(&Default::default()), size);
            self.blit.set_texture(&gpu.device, backdrop, [0, 0, size[0], size[1]], [false; 2]);
        }
        self.blit.draw(encoder, view, (size[0], size[1]));
        if moves {
            self.window.request_redraw();
        }
    }
}

struct App {
    proxy: EventLoopProxy<Event>,
    gpu: Gpu,
    saved: Saved,
    options: Options,
    screen: Option<Screen>,
    game: Option<Game>,
    /// How many were started.
    games: u32,
    /// Lossless Scaling was asked for in this game.
    pads: Pads,
    /// The gamepad that was there last.
    pad_name: Option<String>,
    /// Keys that are held.
    keys: Vec<KeyCode>,
    /// Fingers on the window, and the mouse as one of them.
    touches: Vec<(u64, PhysicalPosition<f64>)>,
    /// Where the right mouse button was pressed, while it tilts the console.
    tilt: Option<PhysicalPosition<f64>>,
    /// Since when the button for going back is held, where buttons are tried out.
    leaving: Option<Instant>,
    /// Moves through menus while a direction is held.
    steer: Steer,
    /// The motors run because both triggers are held where buttons are tried out.
    is_shaking: bool,
    mouse: PhysicalPosition<f64>,
    error: Option<String>,
    /// The thread of the last game.
    console: Option<std::thread::JoinHandle<()>>,
}

const MOUSE: u64 = u64::MAX;

impl App {
    fn redraw(&self) {
        if let Some(screen) = &self.screen {
            screen.window.request_redraw();
        }
    }

    fn scan(&mut self) {
        let (proxy, folders) = (self.proxy.clone(), self.saved.settings.folders.clone());
        if let Some(screen) = &mut self.screen {
            screen.shell.scanning();
        }
        std::thread::spawn(move || {
            let start = Instant::now();
            let found = library::scan(&folders);
            let took = start.elapsed().as_millis();
            renegadelog::info!(App, "Found {} programs in {} folders, in {took} ms", found.len(), folders.len());
            // This only fails when the window is already gone.
            let _ = proxy.send_event(Event::Found(found));
        });
    }

    /// A game that is told to end still keeps its compiled code, which takes a moment.
    fn wait_for_console(&mut self) {
        const LONGEST: Duration = Duration::from_secs(5);
        let start = Instant::now();
        while self.console.as_ref().is_some_and(|c| !c.is_finished()) && start.elapsed() < LONGEST {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn play(&mut self, path: PathBuf, card: Option<PathBuf>) {
        if self.game.is_some() {
            return;
        }
        self.games += 1;
        let number = self.games;
        let title = library::shown_name(&path);
        self.saved.enter(crate::own::key(&path));
        let settings = &self.saved.settings;
        VOLUME.store(settings.volume, Ordering::Relaxed);
        STRENGTH.store(settings.rumble, Ordering::Relaxed);
        settings.apply();
        let sound = self.options.sound.clone().or_else(Sound::host);
        let (engine, network, gpu) = (self.options.engine, settings.network.access(), self.gpu.clone());
        let link = Arc::new(Link::default());
        let (console, proxy, at) = (link.clone(), self.proxy.clone(), path.clone());
        let (accounts, pads) = (settings.accounts.clone(), self.pads.clone());
        let miis = figures::miis(&settings.figures);
        let started = std::thread::Builder::new().name("console".into()).spawn(move || {
            let tell = |event: fn(u32) -> Event| drop(proxy.send_event(event(number)));
            let end = Launcher::new(at, card, engine, sound, network, Some(gpu));
            let end = end.and_then(|mut launcher| {
                launcher.users = accounts.users();
                launcher.miis = miis;
                let changed = proxy.clone();
                launcher.tell_miis = Some(Arc::new(move |all| drop(changed.send_event(Event::Miis(all.to_vec())))));
                run_console(launcher, &console, pads, tell)
            }).map_err(|e| e.to_string());
            let _ = proxy.send_event(Event::Ended(number, end));
        });
        match started {
            Ok(console) => self.console = Some(console),
            Err(error) => {
                self.saved.leave();
                renegadelog::error!(App, "The game cannot start: {error}");
                return;
            }
        }
        self.game = Some(Game { number, link, path, title: title.clone(), start: Instant::now(), frame: None, has_menu: false, keyboard: None, open: Default::default(), is_hushed: false });
        if let Some(screen) = &mut self.screen {
            screen.scene.state().stir();
            screen.window.set_title(&format!("{title} - Renegade"));
            if self.saved.settings.fullscreen {
                screen.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
        }
        self.redraw();
    }

    fn ended(&mut self, events: &ActiveEventLoop, end: Result<(End, String), String>) {
        self.close_screens();
        let Some(game) = self.game.take() else { return };
        renegadekernel::set_speed(100);
        self.saved.add_time(game.path, game.start.elapsed());
        self.saved.leave();
        self.saved.save();
        self.saved.settings.apply();
        let problem = match end {
            Ok((End::Exited, _)) => None,
            Ok((_, text)) | Err(text) => Some(text),
        };
        if let Some(text) = &problem {
            renegadelog::error!(App, "Stopped: {text}");
        }
        if self.options.direct.is_some() {
            self.error = problem;
            return events.exit();
        }
        self.keys.clear();
        self.touches.clear();
        if let Some(screen) = &mut self.screen {
            screen.presenter.clear();
            screen.made.clear();
            screen.frames.forget();
            screen.due = None;
            screen.shell.loaded();
            screen.shell.sort(&self.saved);
            screen.scene.state().light(screen.shell.color());
            screen.window.set_title("Renegade");
            if let Some(text) = problem {
                screen.message.tell(format!("{} stopped: {text}", game.title));
            }
        }
        self.redraw();
    }

    fn act(&mut self, action: Action) {
        let Some(screen) = &mut self.screen else { return };
        match action {
            Action::Play(path) => self.play(path, None),
            Action::Save => self.apply(),
            Action::Scan => self.scan(),
            Action::ChooseFolder => {
                let (proxy, dialog) = (self.proxy.clone(), rfd::FileDialog::new().set_parent(&screen.window));
                std::thread::spawn(move || {
                    if let Some(folder) = dialog.set_title("The folder with your games").pick_folder() {
                        let _ = proxy.send_event(Event::Folder(folder));
                    }
                });
            }
            Action::ChoosePicture(id) => {
                let (proxy, dialog) = (self.proxy.clone(), rfd::FileDialog::new().set_parent(&screen.window));
                let dialog = dialog.add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "webp"]);
                std::thread::spawn(move || {
                    if let Some(file) = dialog.set_title("A picture for the account").pick_file() {
                        let _ = proxy.send_event(Event::Picture(id, file));
                    }
                });
            }
            Action::BringSave(program, from) => {
                let proxy = self.proxy.clone();
                std::thread::spawn(move || drop(proxy.send_event(Event::SaveIsDone(imports::told(program, &from)))));
            }
            Action::ChooseSave(program, is_folder) => {
                let (proxy, dialog) = (self.proxy.clone(), rfd::FileDialog::new().set_parent(&screen.window));
                std::thread::spawn(move || {
                    let dialog = dialog.set_title("The save for this game");
                    if let Some(from) = if is_folder { dialog.pick_folder() } else { dialog.pick_file() } {
                        let _ = proxy.send_event(Event::Save(program, from));
                    }
                });
            }
            Action::ExportSave(program) => {
                let (proxy, dialog) = (self.proxy.clone(), rfd::FileDialog::new().set_parent(&screen.window));
                let dialog = dialog.add_filter("ZIP", &["zip"]).set_file_name(format!("{program:016x}.zip"));
                std::thread::spawn(move || {
                    let Some(to) = dialog.set_title("Where your save goes").save_file() else { return };
                    let text = match imports::pack(&imports::place(program), &to) {
                        Ok(()) => format!("Your save is in {}", to.display()),
                        Err(error) => format!("The save cannot be exported: {error}"),
                    };
                    let _ = proxy.send_event(Event::SaveIsDone(text));
                });
            }
            Action::ChooseExtra(program, is_folder) => {
                let (proxy, dialog) = (self.proxy.clone(), rfd::FileDialog::new().set_parent(&screen.window));
                std::thread::spawn(move || {
                    let dialog = dialog.set_title("An update or add-on for this game").add_filter("Updates and add-ons", &["nsp", "xci", "nca"]);
                    let all = if is_folder { dialog.pick_folder().map(|f| vec![f]) } else { dialog.pick_files() };
                    if let Some(all) = all {
                        let text: Vec<_> = all.iter().map(|from| extras::told(program, from)).collect();
                        let _ = proxy.send_event(Event::SaveIsDone(text.join(" ")));
                    }
                });
            }
            Action::ChooseMod(program, is_folder) => {
                let (proxy, dialog) = (self.proxy.clone(), rfd::FileDialog::new().set_parent(&screen.window));
                std::thread::spawn(move || {
                    let dialog = dialog.set_title("A mod for this game").add_filter("ZIP", &["zip"]);
                    if let Some(from) = if is_folder { dialog.pick_folder() } else { dialog.pick_file() } {
                        let _ = proxy.send_event(Event::SaveIsDone(mods::bring::told(program, &from)));
                    }
                });
            }
            Action::Quit => {
                let _ = self.proxy.send_event(Event::Quit);
            }
            Action::ShowFolder(folder) => {
                let _ = std::fs::create_dir_all(&folder);
                let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
                if let Err(error) = std::process::Command::new(program).arg(folder).spawn() {
                    screen.message.tell(format!("The folder cannot be opened: {error}"));
                }
            }
            Action::ShowPage => {
                if let Err(error) = github::open() {
                    screen.message.tell(format!("The browser cannot be opened: {error}"));
                }
            }
            Action::ShowAddress(address) => {
                if let Err(error) = github::open_page(&address) {
                    screen.message.tell(format!("The browser cannot be opened: {error}"));
                }
            }
            Action::Fullscreen => self.wish(Wish::Fullscreen),
            Action::Light(color) => screen.scene.state().light(color),
            Action::Wave(at, strength) => {
                let scale = screen.gui.context.pixels_per_point();
                screen.scene.state().wave(at.x * scale, at.y * scale, strength);
            }
        }
        self.redraw();
    }

    /// The settings were changed.
    fn apply(&mut self) {
        VOLUME.store(self.saved.settings.volume, Ordering::Relaxed);
        let strength = self.saved.settings.rumble;
        if STRENGTH.swap(strength, Ordering::Relaxed) != strength {
            self.pads.rumble.try_out();
        }
        self.saved.settings.apply();
        if let Some(screen) = &mut self.screen {
            screen.set_vsync(self.saved.settings.vsync);
        }
        renegadelog::set_level(self.saved.settings.log.level());
        self.saved.save();
        self.load_lossless();
    }

    /// Another window is in use, or this one is again.
    fn away(&mut self, is_away: bool) {
        renegadekernel::set_speed(100);
        let settings = &self.saved.settings;
        VOLUME.store(if is_away && settings.mutes_away { 0 } else { settings.volume }, Ordering::Relaxed);
        if let Some(game) = self.game.as_ref().filter(|g| !g.has_menu) {
            game.link.paused.store(is_away && settings.pauses_away, Ordering::Relaxed);
        }
    }

    /// Loads the user's own frame generation if they want it.
    fn load_lossless(&mut self) {
        let settings = &self.saved.settings;
        if let (Smoothing::Lossless, Some(dll)) = (settings.smoothing, &settings.lossless) {
            let events = self.proxy.clone();
            lossless::load(dll, &self.gpu.device, move || drop(events.send_event(Event::Lossless)));
        }
    }

    fn wish(&mut self, wish: Wish) {
        let Some(screen) = &mut self.screen else { return };
        match (wish, &mut self.game) {
            (Wish::Fullscreen, _) => {
                let now = screen.window.fullscreen().is_none();
                screen.window.set_fullscreen(now.then_some(Fullscreen::Borderless(None)));
            }
            (Wish::Save, _) => self.apply(),
            (_, None) => {}
            (Wish::Menu(open), Some(game)) => {
                renegadelog::debug!(App, "The menu {}", if open { "opens" } else { "closes" });
                game.has_menu = open;
                screen.menu.is_new = open;
                game.link.paused.store(open, Ordering::Relaxed);
                renegadekernel::set_speed(100);
                // Nothing is held any more once the menu closes.
                self.keys.clear();
                self.touches.clear();
                self.update_controller();
                self.show_page(!open);
            }
            (Wish::Picture, Some(game)) => {
                if let Some(frame) = &mut game.frame {
                    fetch(&self.gpu, frame);
                }
                let told = match game.frame.as_ref().map(|f| save_picture(f.width, f.height, &f.pixels)) {
                    Some(Ok(name)) if self.saved.settings.shows_notices => {
                        renegadelog::info!(App, "Saved {name}");
                        if let Some(frame) = game.frame.clone() {
                            self.saved_picture(frame.width, frame.height, &frame.pixels);
                        }
                        return;
                    }
                    Some(Ok(name)) => format!("Saved {name}"),
                    Some(Err(error)) => format!("The picture cannot be saved: {error}"),
                    None => "There is no picture yet".into(),
                };
                renegadelog::info!(App, "{told}");
                screen.message.tell(told);
            }
            (Wish::Restart, Some(game)) => {
                game.link.restart.store(true, Ordering::Relaxed);
                self.wish(Wish::Menu(false));
            }
            (Wish::State(step), Some(game)) => {
                *game.link.step.lock().unwrap() = Some(step);
                self.wish(Wish::Menu(false));
            }
            (Wish::Quit, Some(game)) => {
                game.has_menu = false;
                game.link.quit.store(true, Ordering::Relaxed);
            }
        }
        self.redraw();
    }

    /// Hands what is held to the console.
    fn update_controller(&mut self) {
        let (Some(game), Some(screen)) = (&mut self.game, &self.screen) else { return };
        let settings = &self.saved.settings;
        let mut others = Vec::new();
        let mut controller = if settings.players > 1 {
            others = players::controllers(settings.players, &settings.bindings, &self.keys, &self.pads.crowd.now());
            others.remove(0)
        } else {
            settings.bindings.controller(&self.keys, &self.pads.now())
        };
        game.is_hushed &= controller.buttons != 0;
        if game.has_menu || game.is_hushed || game.keyboard.is_some() || game.open.is_there() {
            controller = Controller::default();
            others.fill(controller);
        } else if let (Some(from), Motion::Posture { turns, .. }) = (self.tilt, &mut controller.motion) {
            // Across the whole window is half a turn.
            let far = |now: f64, from: f64, size: u32| ((now - from) / size.max(1) as f64 * 0.5).clamp(-0.25, 0.25) as f32;
            let x = far(self.mouse.x, from.x, screen.config.width);
            turns[0] -= far(self.mouse.y, from.y, screen.config.height);
            // Around the screen's middle with Shift, and to the sides without.
            if self.keys.iter().any(|k| matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight)) {
                turns[1] += x;
            } else {
                turns[2] -= x;
            }
        }
        if let Some(place) = screen.presenter.place((screen.config.width, screen.config.height)) {
            for (i, (slot, (_, at))) in controller.touches.iter_mut().zip(&self.touches).enumerate() {
                *slot = touch(place, *at, i as u32);
            }
        }
        *game.link.controller.lock().unwrap() = controller;
        *game.link.others.lock().unwrap() = others;
    }

    /// The keyboard on the screen, if it is open and nothing is over it.
    fn keyboard(&mut self) -> Option<&mut Keyboard> {
        self.game.as_mut().filter(|g| !g.has_menu)?.keyboard.as_mut()
    }

    /// Something was typed, or somebody clicked.
    fn finish_keyboard(&mut self) {
        self.finish_keyboard_if_done();
        self.redraw();
    }

    /// Gives the program the text once it is there.
    fn finish_keyboard_if_done(&mut self) {
        if let Some(answer) = self.keyboard().and_then(Keyboard::answer) {
            if let Some(game) = &mut self.game {
                (game.keyboard, game.is_hushed) = (None, true);
                *game.link.answer.lock().unwrap() = Some(answer);
            }
            self.keys.clear();
            self.touches.clear();
            self.update_controller();
            self.redraw();
        }
    }

    /// A finger of the window. `None` lifts it.
    fn finger(&mut self, id: u64, at: Option<PhysicalPosition<f64>>) {
        /// This many at once open the menu, for those who have no keyboard.
        const FOR_MENU: usize = 4;
        let before = self.touches.len();
        match (self.touches.iter().position(|t| t.0 == id), at) {
            (Some(i), Some(at)) => self.touches[i].1 = at,
            (Some(i), None) => drop(self.touches.remove(i)),
            (None, Some(at)) => self.touches.push((id, at)),
            (None, None) => return,
        }
        if self.touches.len() == FOR_MENU && before < FOR_MENU {
            return self.wish(Wish::Menu(true));
        }
        self.update_controller();
    }

    /// Whether keys and buttons are only tried out, and must not do anything else.
    fn is_testing(&self) -> bool {
        let Some(screen) = &self.screen else { return false };
        match &self.game {
            Some(game) => game.has_menu && screen.menu.is_testing(),
            None => screen.shell.page == Page::Controls && screen.shell.controls.is_trying,
        }
    }

    /// Whether it can be seen how the gamepad is held.
    fn shows_controls(&self) -> bool {
        let Some(screen) = &self.screen else { return false };
        match &self.game {
            Some(game) => game.has_menu && screen.menu.shows_controls(),
            None => screen.shell.page == Page::Controls,
        }
    }

    fn stop_testing(&mut self) {
        self.leaving = None;
        self.feel(false);
        let Some(screen) = &mut self.screen else { return };
        if self.game.is_some() {
            screen.menu.stop_testing(&screen.gui.context);
        } else {
            screen.shell.controls = Default::default();
        }
        self.redraw();
    }

    fn pad(&mut self, pressed: Option<Button>) {
        let menus = self.saved.settings.bindings.for_menus(&self.pads.now());
        if let Some(keyboard) = self.keyboard() {
            if let Some(button) = pressed {
                keyboard.button(&menus, button);
            }
            return self.finish_keyboard();
        }
        if self.has_dialog() {
            return self.dialog_button(pressed);
        }
        let is_testing = self.is_testing();
        self.feel(is_testing);
        let Some(screen) = &mut self.screen else { return };
        let bindings = &mut self.saved.settings.bindings;
        let is_menu = self.game.as_ref().is_some_and(|g| g.has_menu);
        let is_playing = self.game.is_some() && !is_menu;
        if is_playing {
            let pad = self.pads.now();
            let both = [Button::LeftThumb, Button::RightThumb];
            let wants_menu = pressed == Some(Button::Mode)
                || pressed.is_some_and(|b| both.contains(&b)) && both.iter().all(|b| pad.buttons.contains(b));
            if wants_menu {
                return self.wish(Wish::Menu(true));
            }
            return self.update_controller();
        }
        let controls = if is_menu { &mut screen.menu.controls } else { &mut screen.shell.controls };
        let is_choosing = controls.is_waiting();
        if is_testing && !is_choosing {
            let back = menus.pad.get(&Control::B);
            let is_held = back.is_some_and(|b| self.pads.now().buttons.contains(b));
            // Only from when it was pressed here.
            self.leaving = match (is_held, pressed == back.copied()) {
                (true, true) => Some(Instant::now()),
                (true, false) => self.leaving,
                (false, _) => None,
            };
            return self.redraw();
        }
        if let Some(button) = pressed {
            if let Some(changed) = controls.button(bindings, button) {
                if changed {
                    self.apply();
                }
                return self.redraw();
            }
            screen.shell.skip_boot();
            // Everywhere else, gamepads are a keyboard with few keys.
            let is = |control| menus.pad.get(&control) == Some(&button);
            let key = match button {
                Button::LeftTrigger => Some(egui::Key::PageUp),
                Button::RightTrigger => Some(egui::Key::PageDown),
                Button::Start if !is_menu && screen.shell.page == Page::Library && !screen.shell.has_options() => {
                    Some(egui::Key::F10)
                }
                _ if is(Control::A) || button == Button::Start => Some(egui::Key::Enter),
                _ if is_menu && is(Control::B) && screen.menu.back() => None,
                _ if is_menu && (is(Control::B) || button == Button::Mode) => return self.wish(Wish::Menu(false)),
                _ if is(Control::B) => Some(egui::Key::Escape),
                _ => None,
            };
            if let Some(key) = key {
                if is_menu || screen.shell.uses_focus() {
                    screen.gui.focus();
                }
                screen.gui.press(key);
            }
        }
        self.steer();
        self.redraw();
    }

    /// Moves through menus with what is held on the gamepad.
    fn steer(&mut self) {
        if self.has_dialog() {
            return self.steer_dialog();
        }
        let is_menu = self.game.as_ref().is_some_and(|g| g.has_menu);
        let is_playing = self.game.is_some() && !is_menu;
        if is_playing || self.is_testing() {
            return self.steer.stop();
        }
        let Some(key) = self.steer.step(&self.pads.now(), Instant::now()) else { return };
        let Some(screen) = &mut self.screen else { return };
        screen.shell.skip_boot();
        if is_menu || screen.shell.uses_focus() {
            screen.gui.focus();
        }
        screen.gui.press(key);
        self.redraw();
    }

    /// Both triggers shake the gamepad where it is tried out.
    fn feel(&mut self, is_testing: bool) {
        let pad = self.pads.now();
        let both = [Button::LeftTrigger2, Button::RightTrigger2].iter().all(|b| pad.buttons.contains(b));
        let wanted = is_testing && both;
        if std::mem::replace(&mut self.is_shaking, wanted) != wanted {
            let strength = wanted as i32 as f32;
            self.pads.rumble.set(Vibration { low: strength, high: strength });
        }
    }

    fn draw(&mut self) {
        const HOLD: f32 = 0.9;
        let leaving = self.leaving.map_or(0.0, |since| since.elapsed().as_secs_f32() / HOLD);
        if leaving >= 1.0 {
            self.stop_testing();
        } else if leaving > 0.0 {
            self.redraw();
        }
        // Nobody else asks the sensors while buttons are tried out.
        let motion = self.shows_controls().then(|| {
            let keys = || self.saved.settings.bindings.controller(&self.keys, &self.pads.now()).motion;
            self.pads.sensors.take().unwrap_or_else(keys)
        });
        let Some(screen) = &mut self.screen else { return };
        let Some(target) = screen.target(&self.gpu) else { return };
        let Gpu { device, queue, .. } = &self.gpu;
        let view = target.texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let size = [screen.config.width, screen.config.height];
        let pad = self.pads.now();
        let held = Held { keys: &self.keys, pad: &pad, motion: motion.unwrap_or_default(), leaving };
        let (mut actions, mut wishes) = (Vec::new(), Vec::new());
        let mut made = None;
        let filter = self.saved.settings.filter;
        for presenter in [&mut screen.presenter, &mut screen.made] {
            presenter.set_filter(filter);
            presenter.set_sharpness(self.saved.settings.sharpness);
            presenter.set_fills(self.saved.settings.fills);
            presenter.set_colors(&self.gpu.queue, self.saved.settings.colors());
        }
        let has_picture = self.game.as_ref().is_some_and(|g| g.frame.is_some());
        let animated = self.saved.settings.animations;
        // Pages come up from white, and have white around them.
        let has_page = self.game.as_ref().is_some_and(|g| !g.has_menu && g.open.has_page());
        if has_page {
            clear_white(&mut encoder, &view);
        } else if has_picture {
            let shown = screen.frames.show(device, &mut encoder, Instant::now());
            screen.due = shown.as_ref().and_then(|s| s.1);
            made = shown.as_ref().map(|_| screen.frames.rate());
            match shown {
                Some((picture, _)) => {
                    screen.made.set_texture(device, &picture, [0, 0, picture.width(), picture.height()], [false; 2]);
                    screen.made.draw(&mut encoder, &view, (size[0], size[1]));
                }
                None => screen.presenter.draw(&mut encoder, &view, (size[0], size[1])),
            }
        } else {
            screen.draw_backdrop(&self.gpu, &mut encoder, &view, animated);
        }
        let Screen { gui, window, shell, menu, message, notices, logo, .. } = screen;
        let saved = &mut self.saved;
        let mut keyboard = self.game.as_mut().and_then(|g| g.keyboard.take());
        let mut dialog = self.game.as_mut().and_then(|g| g.open.dialog.take());
        let game = self.game.as_ref();
        // While nothing is over the program, there is nothing to work out.
        let shows_ui = !has_picture || game.is_some_and(|g| g.has_menu) || saved.settings.shows_speed || saved.settings.shows_shaders || message.is_there() || keyboard.is_some() || dialog.is_some() || notices.is_there();
        if shows_ui {
            let has_library = self.options.direct.is_none();
            gui.draw(device, queue, &mut encoder, &view, window, size, |context| {
                if !has_picture {
                    shell.shaders = game.map_or((0, 0), |g| *g.link.shaders.lock().unwrap());
                    actions.extend(shell.show(context, logo, saved, &held));
                }
                if let Some(game) = game {
                    if saved.settings.shows_speed && has_picture && !game.has_menu {
                        show_speed(context, *game.link.speed.lock().unwrap(), made);
                    }
                    if saved.settings.shows_shaders && has_picture && !game.has_menu {
                        shaders::show(context, building());
                    }
                    if let Some(keyboard) = keyboard.as_mut().filter(|_| !game.has_menu) {
                        keyboard.show(context, &saved.settings.bindings.for_menus(&pad), &pad);
                    }
                    if let Some(dialog) = dialog.as_mut().filter(|_| !game.has_menu) {
                        let people = &mut saved.settings.players;
                        let before = *people;
                        dialog.show(context, &self.pads.crowd.now(), people);
                        if *people != before {
                            wishes.push(Wish::Save);
                        }
                    }
                    if game.has_menu {
                        wishes.extend(menu.show(context, logo, &game.title, has_library, &mut saved.settings, &held));
                    }
                }
                notices.show(context);
                message.show(context);
            });
        } else {
            gui.next = None;
        }
        for controls in [&mut shell.controls, &mut menu.controls] {
            if let Some(strength) = controls.shake.take() {
                self.pads.rumble.shake(strength, Duration::from_millis(500));
            }
        }
        queue.submit([encoder.finish()]);
        window.pre_present_notify();
        target.present();
        if let (Some(game), Some(keyboard)) = (&mut self.game, keyboard) {
            game.keyboard = Some(keyboard);
            self.finish_keyboard_if_done();
        }
        if let (Some(game), Some(dialog)) = (&mut self.game, dialog) {
            game.open.dialog = Some(dialog);
            self.finish_dialog();
        }
        actions.into_iter().for_each(|a| self.act(a));
        wishes.into_iter().for_each(|w| self.wish(w));
        if has_page {
            self.open_page();
            self.tell_page(made);
        }
    }

    fn key(&mut self, key: KeyCode, is_down: bool, repeats: bool) {
        let is_menu = self.game.as_ref().is_some_and(|g| g.has_menu);
        let is_playing = self.game.is_some();
        let is_testing = self.is_testing();
        let Some(screen) = &mut self.screen else { return };
        if is_down && !repeats {
            let controls = if is_menu { &mut screen.menu.controls } else { &mut screen.shell.controls };
            if let Some(changed) = controls.key(&mut self.saved.settings.bindings, key) {
                if changed {
                    self.apply();
                }
                return self.redraw();
            }
            screen.shell.skip_boot();
            match key {
                KeyCode::Escape if is_testing => return self.stop_testing(),
                KeyCode::Escape if is_playing => return self.wish(Wish::Menu(!is_menu)),
                KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight
                    if !is_playing && screen.shell.uses_focus() =>
                {
                    screen.gui.focus();
                }
                KeyCode::F11 => return self.wish(Wish::Fullscreen),
                KeyCode::F12 => return self.wish(Wish::Picture),
                KeyCode::F5 if is_playing => return self.wish(Wish::State(Step::Save)),
                KeyCode::F9 if is_playing => return self.wish(Wish::State(Step::Load)),
                KeyCode::F3 => {
                    self.saved.settings.shows_speed ^= true;
                    return self.redraw();
                }
                _ => {}
            }
        }
        if key == KeyCode::Tab && is_playing {
            renegadekernel::set_speed(if is_down && !is_menu { self.saved.settings.fast } else { 100 });
        }
        self.keys.retain(|&k| k != key);
        if is_down {
            self.keys.push(key);
        }
        self.update_controller();
        if !is_playing || is_menu {
            self.redraw();
        }
    }
}

/// Where a finger is on the console's screen, if it is on the picture at all.
fn touch([x, y, w, h]: [f32; 4], at: PhysicalPosition<f64>, finger: u32) -> Option<Touch> {
    let part = |at: f64, start: f32, size: f32, whole: u32| {
        let part = (at as f32 - start) / size;
        (0.0..1.0).contains(&part).then_some((part * whole as f32) as u32)
    };
    Some(Touch { finger, x: part(at.x, x, w, SCREEN.0)?, y: part(at.y, y, h, SCREEN.1)? })
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        let (side, pixels) = logo::icon();
        let attributes = Window::default_attributes()
            .with_title("Renegade")
            // It shows once there is something in it.
            .with_visible(false)
            .with_inner_size(LogicalSize::new(1280, 720))
            .with_min_inner_size(LogicalSize::new(560, 400))
            .with_window_icon(Icon::from_rgba(pixels, side, side).ok());
        let direct = self.options.direct.as_ref().map(|d| (d.path.clone(), d.card.clone()));
        let animated = self.saved.settings.animations && direct.is_none();
        let window = events.create_window(attributes).map_err(|e| e.to_string());
        match window.and_then(|w| Screen::new(w, &self.gpu, animated)) {
            Ok(mut screen) => {
                screen.set_vsync(self.saved.settings.vsync);
                self.screen = Some(screen);
            }
            Err(error) => {
                self.error = Some(error);
                return events.exit();
            }
        }
        let proxy = self.proxy.clone();
        self.pads.listen(move |pressed| proxy.send_event(Event::Pad(pressed)).is_ok());
        match direct {
            Some((path, card)) => {
                if let Some(screen) = &mut self.screen {
                    screen.shell.start(library::shown_name(&path));
                }
                self.play(path, card);
            }
            None => self.scan(),
        }
        // Hidden windows are never asked to draw, so the first picture comes without that.
        self.draw();
        if let Some(screen) = &self.screen {
            screen.window.set_visible(true);
        }
        self.load_lossless();
        self.redraw();
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        match event {
            Event::Frame(number) => {
                let (Some(screen), Some(game)) = (&mut self.screen, &mut self.game) else { return };
                let frame = game.link.frame.lock().unwrap().take();
                let Some(f) = frame.filter(|_| game.number == number) else { return };
                let shown = f.image.as_ref();
                match shown.and_then(|s| Some((s, texture_of(&s.image)?))) {
                    Some((s, texture)) => {
                        let area = s.real_area([texture.width(), texture.height()]);
                        screen.presenter.set_texture(&self.gpu.device, &texture, area, s.mirrored);
                    }
                    None => screen.presenter.set_picture(&self.gpu.device, &self.gpu.queue, f.width, f.height, &f.pixels),
                }
                game.frame = Some(f);
                let method = match self.saved.settings.smoothing.method() {
                    // Until the DLL is there, and if it does not work.
                    Method::Lossless if !screen.frames.has_lossless() => Method::Fine,
                    method => method,
                };
                screen.frames.set(method, self.saved.settings.times);
                if let Some((from, area, mirrored)) = screen.presenter.source().filter(|_| screen.frames.is_on()) {
                    let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
                    screen.frames.take(&self.gpu.device, &mut encoder, from, area, mirrored, Instant::now());
                    self.gpu.queue.submit([encoder.finish()]);
                }
                screen.shell.loaded();
                self.redraw();
            }
            Event::Question(number) => {
                if let Some(game) = self.game.as_mut().filter(|g| g.number == number) {
                    let question = game.link.question.lock().unwrap().take();
                    game.keyboard = question.map(Keyboard::new);
                }
                self.keys.clear();
                self.touches.clear();
                self.update_controller();
                self.redraw();
            }
            Event::Screen(number) => self.open_screen(number),
            Event::Notice(number) => self.tell_notices(number),
            Event::Web(number, told) => self.heard(number, told),
            Event::Told(number) => {
                let game = self.game.as_ref().filter(|g| g.number == number);
                let told = game.and_then(|g| g.link.told.lock().unwrap().take());
                if let (Some(told), Some(screen)) = (told, &mut self.screen) {
                    screen.message.tell(told);
                }
                self.redraw();
            }
            Event::Ended(number, end) => {
                if self.game.as_ref().is_some_and(|g| g.number == number) {
                    self.ended(events, end);
                }
            }
            Event::Miis(all) => {
                figures::take(&mut self.saved.settings.figures, &all);
                self.saved.save();
            }
            Event::Lossless => {
                if let (Some(screen), Some(lossless)) = (&mut self.screen, lossless::ready()) {
                    screen.frames.set_lossless(lossless);
                }
                self.redraw();
            }
            Event::Pad(pressed) => {
                self.notice_pad();
                self.pad(pressed);
            }
            Event::Found(programs) => {
                if let Some(screen) = &mut self.screen {
                    screen.shell.set_programs(&screen.gui.context, programs, &self.saved);
                    // The start animation has its own color.
                    if !screen.shell.is_booting() {
                        screen.scene.state().light(screen.shell.color());
                    }
                }
                self.redraw();
            }
            Event::Quit => events.exit(),
            Event::Folder(folder) => {
                if !self.saved.settings.folders.contains(&folder) {
                    self.saved.settings.folders.push(folder);
                    self.saved.save();
                }
                self.scan();
                self.redraw();
            }
            Event::Save(program, from) => self.act(Action::BringSave(program, from)),
            Event::SaveIsDone(text) => {
                if let Some(screen) = &mut self.screen {
                    screen.shell.look_again();
                    screen.message.tell(text);
                }
                self.redraw();
            }
            Event::Picture(id, file) => {
                let result = self.saved.settings.accounts.find(&id).map(|account| account.set_picture(&file));
                if let Some(screen) = &mut self.screen {
                    screen.shell.pictures.forget(&id);
                    if let Some(Err(error)) = result {
                        screen.message.tell(format!("The picture cannot be used: {error}"));
                    }
                }
                self.redraw();
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let is_typing = self.keyboard().is_some();
        let has_dialog = self.has_dialog();
        let is_playing = self.game.as_ref().is_some_and(|g| !g.has_menu && g.frame.is_some()) && !is_typing && !has_dialog;
        let is_testing = self.is_testing();
        if let Some(screen) = &mut self.screen {
            // Where keys are tried out, the page must not react to them.
            let is_choosing = (is_testing || is_typing) && matches!(event, WindowEvent::KeyboardInput { .. });
            let is_drawing = matches!(event, WindowEvent::RedrawRequested);
            if !is_playing && !is_choosing && !is_drawing && screen.gui.event(&screen.window, &event) {
                screen.window.request_redraw();
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                if let Some(game) = self.game.take() {
                    game.link.quit.store(true, Ordering::Relaxed);
                    self.saved.add_time(game.path, game.start.elapsed());
                }
                // What is left to do does not need it.
                if let Some(screen) = &self.screen {
                    screen.window.set_visible(false);
                }
                events.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(screen) = &mut self.screen {
                    screen.resize(&self.gpu, size.width, size.height);
                }
                self.fit_page();
            }
            WindowEvent::RedrawRequested => {
                awake::keep(self.game.as_ref().is_some_and(|g| !g.has_menu));
                self.draw();
            }
            WindowEvent::Focused(true) => self.away(false),
            // The page has it now.
            WindowEvent::Focused(false) if has_dialog => self.keys.clear(),
            WindowEvent::Focused(false) => {
                self.away(true);
                // Releases outside the window are never reported.
                self.keys.clear();
                self.touches.clear();
                self.tilt = None;
                self.update_controller();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    let is_ours = matches!(key, KeyCode::F3 | KeyCode::F5 | KeyCode::F9 | KeyCode::F11 | KeyCode::F12);
                    if let Some(keyboard) = self.keyboard().filter(|_| !is_ours) {
                        if event.state == ElementState::Pressed {
                            keyboard.key(key, event.text.as_deref());
                        }
                        return self.finish_keyboard();
                    }
                    let is_down = event.state == ElementState::Pressed;
                    if has_dialog && !is_ours && self.dialog_key(key, is_down) {
                        return;
                    }
                    self.key(key, is_down, event.repeat);
                }
            }
            WindowEvent::Touch(touch) if is_playing => {
                let is_down = matches!(touch.phase, TouchPhase::Started | TouchPhase::Moved);
                self.finger(touch.id, is_down.then_some(touch.location));
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = position;
                if is_playing && self.touches.iter().any(|t| t.0 == MOUSE) {
                    self.finger(MOUSE, Some(position));
                }
                if is_playing && self.tilt.is_some() {
                    self.update_controller();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.tilt = (is_playing && state == ElementState::Pressed).then_some(self.mouse);
                self.update_controller();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if let Some(screen) = &mut self.screen {
                    screen.shell.skip_boot();
                }
                if is_playing && self.saved.settings.mouse_touches {
                    self.finger(MOUSE, (state == ElementState::Pressed).then_some(self.mouse));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        // Nothing runs here until there is something new to show.
        if self.steer.due().is_some_and(|due| due <= Instant::now()) {
            self.steer();
        }
        let next = self.screen.as_ref().and_then(|s| [s.gui.next, s.due, self.steer.due()].into_iter().flatten().min());
        events.set_control_flow(match next {
            Some(time) if time <= Instant::now() => {
                if let Some(screen) = &mut self.screen {
                    screen.due = None;
                }
                self.redraw();
                ControlFlow::Wait
            }
            Some(time) => ControlFlow::WaitUntil(time),
            None => ControlFlow::Wait,
        });
    }
}

fn clear_white(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("white"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops })],
        ..Default::default()
    });
}

/// Saves a picture in the folder for them, and returns its name.
fn save_picture(width: u32, height: u32, pixels: &[u8]) -> std::io::Result<String> {
    let folder = data::screenshots();
    std::fs::create_dir_all(&folder)?;
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let path: &Path = &folder.join(format!("renegade-{time}.png"));
    std::fs::write(path, png::encode(width, height, pixels))?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_land_where_the_picture_is() {
        // A picture with black on both sides.
        let place = [100.0, 0.0, 640.0, 360.0];
        let at = |x, y| touch(place, PhysicalPosition::new(x, y), 3).map(|t| (t.finger, t.x, t.y));
        assert_eq!(at(100.0, 0.0), Some((3, 0, 0)));
        assert_eq!(at(420.0, 180.0), Some((3, 640, 360)));
        assert_eq!(at(739.9, 359.9), Some((3, 1279, 719)));
        assert_eq!((at(99.0, 10.0), at(740.0, 10.0)), (None, None));
    }
}
