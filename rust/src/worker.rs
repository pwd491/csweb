// worker.rs

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use libservo::{
    Code, DeviceIntPoint, DeviceIntRect, InputEvent, KeyState, KeyboardEvent, Location, Modifiers,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, RenderingContext, Servo, ServoBuilder,
    SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate, WheelDelta, WheelEvent,
    WheelMode,
};
use url::Url;

use crate::input::{modifiers_from_bits, mouse_button, point, resolve_key};
use crate::types::{Cmd, Shared, lock};
use crate::console::{self, LogLevel};

const POLL_INTERVAL: Duration = Duration::from_millis(4);
const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(50);
const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(16);

struct Delegate {
    frame_ready: Cell<bool>,
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _webview: WebView) {
        self.frame_ready.set(true);
    }

    fn notify_load_status_changed(&self, _webview: WebView, status: libservo::LoadStatus) {
        log::info!("load status: {status:?}");
    }
}

struct WorkerView {
    webview: WebView,
    delegate: Rc<Delegate>,
    shared: Arc<Mutex<Shared>>,
    last_paint: Instant,
    context: Rc<SoftwareRenderingContext>,
    visible: bool,
}

#[derive(Default)]
struct Worker {
    servo: Option<Servo>,
    views: HashMap<u64, WorkerView>,
}

impl Worker {
    fn servo(&mut self) -> &Servo {
        self.servo.get_or_insert_with(|| ServoBuilder::default().build())
    }

    fn create(
        &mut self,
        id: u64,
        width: u32,
        height: u32,
        url: Url,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<(), String> {
        let context = Rc::new(
            SoftwareRenderingContext::new(PhysicalSize::new(width, height))
                .map_err(|e| format!("Rendering context creation failed: {e:?}"))?,
        );
        context
            .make_current()
            .map_err(|e| format!("make_current failed: {e:?}"))?;

        let servo = self.servo();
        let delegate = Rc::new(Delegate {
            frame_ready: Cell::new(true),
        });
        let rendering_context: Rc<dyn RenderingContext> = context.clone();

        log::info!("create view {id}: {width}x{height}");
        let webview = WebViewBuilder::new(servo, rendering_context)
            .url(url)
            .delegate(delegate.clone())
            .build();
        webview.show();
        webview.set_focused(true);
        servo.spin_event_loop();

        self.views.insert(
            id,
            WorkerView {
                webview,
                delegate,
                shared,
                last_paint: Instant::now() - MIN_FRAME_INTERVAL,
                context,
                visible: true,
            },
        );
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Create { id, width, height, url, shared } => {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    self.create(id, width, height, url, shared.clone())
                }))
                .unwrap_or_else(|_| Err("Panic while creating view".to_owned()));

                if let Err(error) = result {
                    console::push(LogLevel::Error, error);
                    lock(&shared).failed = true;
                }
            }
            Cmd::Shutdown { done } => {
                self.views.clear();
                drop(self.servo.take());
                let _ = done.send(());
                log::info!("Shutdown complete");
                return false;
            }
            Cmd::Destroy { id } => {
                self.views.remove(&id); // drops webview first, context last
            }
            Cmd::SetVisible { id, visible } => {
                if let Some(v) = self.views.get_mut(&id) {
                    if v.visible != visible {
                        v.visible = visible;

                        if visible {
                            v.webview.show();
                            v.webview.set_focused(true);
                            v.last_paint = Instant::now() - MIN_FRAME_INTERVAL;
                            v.delegate.frame_ready.set(true);
                            log::info!("view {id} is now visible");
                        } else {
                            v.webview.set_focused(false);
                            v.webview.hide();
                            log::info!("view {id} is now unvisible");
                        }
                    }
                }
            }
            Cmd::Load { id, url } => {
                if let Some(v) = self.views.get(&id) {
                    v.webview.load(url);
                }
            }
            Cmd::Reload { id } => {
                if let Some(v) = self.views.get(&id) {
                    v.webview.reload();
                }
            }
            Cmd::GoBack { id } => {
                if let Some(v) = self.views.get(&id) {
                    v.webview.go_back(1);
                }
            }
            Cmd::GoForward { id } => {
                if let Some(v) = self.views.get(&id) {
                    v.webview.go_forward(1);
                }
            }
            Cmd::Resize { id, width, height } => {
                if let Some(v) = self.views.get(&id) {
                    let size = PhysicalSize::new(width, height);
                    let _ = v.context.make_current();
                    v.webview.resize(size);
                    v.delegate.frame_ready.set(true);
                    log::info!("view {id} resized to {width}x{height}");
                }
            }
            Cmd::HiDPIScale { id, scale } => {
                if let Some(v) = self.views.get(&id) {
                    let _ = v.context.make_current();
                    let mut factor = v.webview.hidpi_scale_factor();
                    factor.0 = scale; // euclid::Scale is a tuple struct
                    v.webview.set_hidpi_scale_factor(factor);
                    v.delegate.frame_ready.set(true);
                    log::info!("view {id} hidpi scale {scale}");
                }
            }
            Cmd::MouseMove { id, x, y } => {
                self.input(id, InputEvent::MouseMove(MouseMoveEvent::new(point(x, y))));
            }
            Cmd::MouseButton {
                id,
                button,
                pressed,
                x,
                y,
            } => {
                let action = if pressed {
                    MouseButtonAction::Down
                } else {
                    MouseButtonAction::Up
                };
                let event = MouseButtonEvent::new(action, mouse_button(button), point(x, y));
                self.input(id, InputEvent::MouseButton(event));
            }
            Cmd::Wheel { id, dx, dy, x, y } => {
                let delta = WheelDelta {
                    x: dx as f64,
                    y: dy as f64,
                    z: 0.0,
                    mode: WheelMode::DeltaLine,
                };
                let event = WheelEvent::new(delta, point(x, y), Modifiers::empty());
                self.input(id, InputEvent::Wheel(event));
            }
            Cmd::Key {
                id,
                down,
                codepoint,
                special,
                mods,
            } => {
                let Some(key) = resolve_key(codepoint, special) else {
                    return true;
                };
                let state = if down { KeyState::Down } else { KeyState::Up };

                // the physical `code` is not known from the engine's key numbers
                let event = KeyboardEvent::new_without_event(
                    state,
                    key,
                    Code::Unidentified,
                    Location::Standard,
                    modifiers_from_bits(mods),
                    false,
                    false,
                );
                self.input(id, InputEvent::Keyboard(event));
            }
        }
        true
    }

    fn input(&self, id: u64, event: InputEvent) {
        if let Some(v) = self.views.get(&id) {
            if v.visible {
                v.webview.notify_input_event(event);
            }
        }
    }

    /// Pump Servo and publish new frames.
    fn tick(&mut self) {
        let Some(servo) = self.servo.as_ref() else {
            return;
        };

        // with several views the "current" context is arbitrary, any of them will do for the spin
        if let Some(v) = self.views.values().next() {
            let _ = v.context.make_current();
        }
        servo.spin_event_loop();

        let now = Instant::now();
        for v in self.views.values_mut() {
            if !v.visible {
                continue;
            }
            if !v.delegate.frame_ready.get() {
                continue;
            }
            if now.duration_since(v.last_paint) < MIN_FRAME_INTERVAL {
                continue; // stay "ready", paint on a later tick
            }
            v.delegate.frame_ready.set(false);
            v.last_paint = now;
            paint_view(v);
        }
    }
}

fn paint_view(v: &mut WorkerView) {
    if let Err(e) = v.context.make_current() {
        log::warn!("paint: make_current failed: {e:?}");
        return;
    }
    v.webview.paint();

    let size = v.context.size();
    let rect = DeviceIntRect::new(
        DeviceIntPoint::new(0, 0),
        DeviceIntPoint::new(size.width as i32, size.height as i32),
    );
    let Some(image) = v.context.read_to_image(rect) else {
        log::warn!("read_to_image returned None ({}x{})", size.width, size.height);
        return;
    };

    let mut shared = lock(&v.shared);
    shared.pixels = image.into_raw();
    shared.width = size.width;
    shared.height = size.height;
    shared.frame_id += 1;
}

fn worker_main(rx: Receiver<Cmd>) {
    let mut worker = Worker::default();
    let mut running = true;
    let poll_interval = if worker.views.values().any(|v| !v.visible) {
        POLL_INTERVAL
    } else {
        IDLE_POLL_INTERVAL
    };

    while running {
        let first = match rx.recv_timeout(poll_interval) {
            Ok(cmd) => Some(cmd),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        let mut pending = first;
        while let Some(cmd) = pending.take().or_else(|| rx.try_recv().ok()) {
            match catch_unwind(AssertUnwindSafe(|| worker.handle(cmd))) {
                Ok(keep_running) => {
                    if !keep_running {
                        running = false;
                        break;
                    }
                }
                Err(_) => {
                    log::error!("panic while handling a command");
                }
            }
        }

        if running {
            if catch_unwind(AssertUnwindSafe(|| worker.tick())).is_err() {
                log::error!("panic while pumping Servo");
            }
        }
    }

    std::mem::forget(worker);
}

static WORKER: OnceLock<Option<Sender<Cmd>>> = OnceLock::new();

pub(crate) fn worker() -> Option<&'static Sender<Cmd>> {
    WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            thread::Builder::new()
                .name("cswebservo".to_owned())
                .stack_size(16 * 1024 * 1024)
                .spawn(move || worker_main(rx))
                .ok()
                .map(|_| tx)
        })
        .as_ref()
}