// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    browser::{Browser, Key},
    render,
};
use alcard_ui::gamepad::{Gamepads, Input, PadButton};
use alcard_ui::preferences::{ConfigSource, Overrides};
use alcard_ui::shm::Buffers;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{calloop::EventLoop, calloop_wayland_source::WaylandSource},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        xdg::{
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
            XdgShell,
        },
        WaylandSurface,
    },
    shm::{Shm, ShmHandler},
};
use std::{error::Error, time::Duration};
use tiny_skia::Pixmap;
use wayland_client::{
    globals::registry_queue_init,
    protocol::{
        wl_keyboard::WlKeyboard,
        wl_output::{self, WlOutput},
        wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
    Connection, Proxy, QueueHandle,
};

struct Runtime {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    window: Window,
    buffers: Buffers,
    keyboard: Option<(WlSeat, WlKeyboard)>,
    focused: bool,
    modifiers: Modifiers,
    size: (u32, u32),
    scale: i32,
    configured: bool,
    pending: bool,
    browser: Browser,

    dirty: bool,
}
pub fn run(initial: Option<&std::path::Path>) -> Result<(), Box<dyn Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Runtime>(&conn)?;
    let qh = queue.handle();
    let mut events = EventLoop::try_new()?;
    WaylandSource::new(conn.clone(), queue).insert(events.handle())?;
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shell = XdgShell::bind(&globals, &qh)?;
    let window = shell.create_window(
        compositor.create_surface(&qh),
        WindowDecorations::RequestServer,
        &qh,
    );
    window.set_app_id("alcard-files");
    let theme_source = ConfigSource::from_environment(Overrides::default());
    let prefs = theme_source.startup().0;
    let mut theme = prefs.theme;
    let mut browser = Browser::new(gio::glib::home_dir(), initial, prefs.locale.resolve())?;
    browser.storage.enable();
    window.set_title(browser.tr("Files", "Файлы", "Archivos"));
    window.set_maximized();
    window.commit();
    let shm = Shm::bind(&globals, &qh)?;
    let buffers = Buffers::new(&shm)?;
    let mut state = Runtime {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        shm,
        window,
        buffers,
        keyboard: None,
        focused: false,
        modifiers: Modifiers::default(),
        size: (320, 152),
        scale: 1,
        configured: false,
        pending: false,
        browser,
        dirty: true,
    };
    let mut image = Pixmap::new(320, 152).unwrap();
    let mut pads = Gamepads::new();
    let mut theme_check = std::time::Instant::now();
    while !state.browser.exit {
        let timeout = if state.browser.sidebar.animation.is_some() {
            16
        } else if state.browser.loading()
            || state.browser.storage.busy()
            || state.browser.job.is_some()
            || state.browser.share.is_some()
            || (state.focused && pads.as_ref().is_some_and(Gamepads::connected))
        {
            80
        } else {
            500
        };
        events.dispatch(Duration::from_millis(timeout), &mut state)?;
        if let Some(pads) = &mut pads {
            for key in pads.poll() {
                if state.focused && !state.browser.editing() {
                    state.input(match key {
                        Input::Soft(PadButton::A) => Key::Soft(0),
                        Input::Soft(PadButton::X) => Key::Soft(1),
                        Input::Soft(PadButton::Share) => Key::Soft(2),
                        Input::Soft(PadButton::Y) => Key::Soft(3),
                        Input::Soft(PadButton::B) => Key::Soft(4),
                        Input::Up => Key::Up,
                        Input::Down => Key::Down,
                        Input::Left => Key::Left,
                        Input::Right => Key::Right,
                    });
                }
            }
        }
        state.dirty |= state.browser.poll();
        if theme_check.elapsed().as_secs() >= 2 {
            theme_check = std::time::Instant::now();
            if let Ok(prefs) = theme_source.load() {
                if prefs.theme != theme {
                    theme = prefs.theme;
                    state.dirty = true;
                }
            }
        }
        if state.configured && !state.pending && state.dirty {
            render::paint(&mut image, &state.browser, &theme);
            let surface = state.window.wl_surface();
            if state
                .buffers
                .attach(&image, surface, state.size, state.scale)?
            {
                if surface.version() >= 3 {
                    surface.set_buffer_scale(state.scale);
                }
                surface.damage(0, 0, i32::MAX, i32::MAX);
                surface.frame(&qh, FrameCallbackData(surface.clone()));
                surface.commit();
                state.pending = true;
                state.dirty = false;
            }
        }
    }
    Ok(())
}
impl CompositorHandler for Runtime {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        scale: i32,
    ) {
        self.scale = scale.max(1);
        self.dirty = true;
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {
        self.pending = false;
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}
impl WindowHandler for Runtime {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.browser.request_close();
        self.dirty = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        c: WindowConfigure,
        _: u32,
    ) {
        self.size = (
            c.new_size.0.map_or(320, |n| n.get()),
            c.new_size.1.map_or(152, |n| n.get()),
        );
        self.configured = true;
        self.dirty = true;
    }
}
impl OutputHandler for Runtime {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}
impl SeatHandler for Runtime {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn new_capability(&mut self, _: &Connection, q: &QueueHandle<Self>, s: WlSeat, c: Capability) {
        if c == Capability::Keyboard && self.keyboard.is_none() {
            if let Ok(k) = self.seats.get_keyboard(q, &s, None) {
                self.keyboard = Some((s, k));
            }
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        s: WlSeat,
        c: Capability,
    ) {
        if c == Capability::Keyboard && self.keyboard.as_ref().is_some_and(|(seat, _)| seat == &s) {
            let (_, k) = self.keyboard.take().unwrap();
            if k.version() >= 3 {
                k.release();
            }
            self.focused = false;
        }
    }
    fn remove_seat(&mut self, c: &Connection, q: &QueueHandle<Self>, s: WlSeat) {
        self.remove_capability(c, q, s, Capability::Keyboard);
    }
}
impl KeyboardHandler for Runtime {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        s: &WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.focused = s == self.window.wl_surface();
    }
    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: &WlSurface,
        _: u32,
    ) {
        self.focused = false;
    }
    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        e: KeyEvent,
    ) {
        if !self.focused || self.modifiers.alt || self.modifiers.logo {
            return;
        }
        let editing = self.browser.editing();
        if self.modifiers.ctrl {
            if editing && matches!(e.keysym, Keysym::u | Keysym::U) {
                self.input(Key::Clear);
            }
            return;
        }
        let key = match e.keysym {
            Keysym::Return | Keysym::KP_Enter => Key::Enter,
            Keysym::Escape => Key::Esc,
            Keysym::BackSpace if editing => Key::Erase,
            Keysym::BackSpace => Key::Esc,
            Keysym::Delete => Key::Delete,
            Keysym::Home => Key::Home,
            Keysym::End => Key::End,
            Keysym::Up => Key::Up,
            Keysym::Down => Key::Down,
            Keysym::Left => Key::Left,
            Keysym::Right => Key::Right,
            Keysym::Tab | Keysym::F3 if !editing => Key::Soft(3),
            Keysym::space if !editing => Key::Soft(1),
            _ if !editing => match e.raw_code {
                5..=9 => Key::Soft((e.raw_code - 5) as usize),
                33 => Key::Up,
                45 => Key::Down,
                44 => Key::Left,
                46 => Key::Right,
                _ => return,
            },
            _ => {
                if let Some(text) = e.utf8 {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        self.input(Key::Text(c));
                    }
                }
                return;
            }
        };
        self.input(key);
    }
    fn repeat_key(
        &mut self,
        c: &Connection,
        q: &QueueHandle<Self>,
        k: &WlKeyboard,
        s: u32,
        e: KeyEvent,
    ) {
        let repeats = self.browser.editing()
            || matches!(e.keysym, Keysym::Up | Keysym::Down)
            || matches!(e.raw_code, 33 | 45);
        if repeats && !matches!(e.keysym, Keysym::Return | Keysym::KP_Enter | Keysym::Escape) {
            self.press_key(c, q, k, s, e);
        }
    }
    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}
impl ShmHandler for Runtime {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}
impl ProvidesRegistryState for Runtime {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
delegate_dispatch2!(Runtime);
delegate_registry!(Runtime);

impl Runtime {
    fn input(&mut self, key: Key) {
        self.browser.input(key);
        self.dirty = true;
    }
}
