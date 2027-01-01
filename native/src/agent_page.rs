//! Fixed Agent operations on the selected browser document.
use crate::{
    agent_bridge::{PageCommand, PointerButton, PointerEvent, Response},
    agent_frames::{Frame, Frames},
    agent_input::Input,
    web_script::{self, FrameTarget, Guard, Reply},
};
use serde_json::{json, Value};
use std::{
    rc::Rc,
    sync::mpsc::SyncSender,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::ICoreWebView2};
use windows::core::{BOOL, PWSTR};
use wry::{WebView, WebViewExtWindows};

const MAX_FILL_BYTES: usize = 4096;
const MAX_SCROLL: u32 = 16000;
const MAX_SELECTED_OPTIONS: usize = 32;
const SCRIPT: &str = include_str!("agent-page.js");
const WORLD: &str = "Rove Agent Page";

const OVERLAY: &str = include_str!("agent-overlay.js");

pub fn show_activity(view: &WebView, access: McpAccess) {
    show_activity_on(&view.webview(), access);
}

fn show_activity_on(core: &ICoreWebView2, access: McpAccess) {
    let config = access.overlay;
    web_script::evaluate(core, WORLD, format!("({OVERLAY})({config}); true"),
        move || (access.allowed)(), Rc::new(|_| {}));
}

pub fn screenshot(
    view: &WebView,
    access: McpAccess,
    deadline: Instant,
    done: impl FnOnce(Option<String>) + Clone + Send + 'static,
) {
    let core = view.webview();
    let allowed = access.allowed.clone();
    let scope = access.scope;
    web_script::evaluate(&view.webview(), WORLD,
        format!("globalThis.__roveActivity?.pauseForCapture('{scope}') ?? true"),
        move || Instant::now() < deadline && allowed(),
        Rc::new(move |paused| {
            if Instant::now() >= deadline || !(access.allowed)() {
                done.clone()(None);
                return;
            }
            // Restore the existing cursor as soon as WebView2 has captured the pixels,
            // without waiting for JPEG encoding on the worker thread.
            let restore = {
                let core = core.clone();
                let access = access.clone();
                move || show_activity_on(&core, access)
            };
            if paused != Some(Value::Bool(true))
                || crate::capture::agent_screenshot(&core, restore.clone(), done.clone()).is_err()
            {
                restore();
                done.clone()(None);
            }
        }),
    );
}

pub fn hide_activity(view: &WebView, scope: Uuid) {
    web_script::evaluate(&view.webview(), WORLD,
        format!("globalThis.__roveActivity?.close('{scope}')"), || true, Rc::new(|_| {}));
}

#[derive(Clone)]
pub struct McpAccess {
    pub overlay: Value,
    pub scope: Uuid,
    pub allowed: Guard,
    pub minimized: bool,
}

pub fn run(
    view: &WebView,
    frames: &Rc<Frames>,
    url: &str,
    command: PageCommand,
    deadline: Instant,
    reply: SyncSender<Response>,
    access: Option<McpAccess>,
) {
    let frame = command.frame().map(str::to_owned);
    let operation = match parameters(command) {
        Ok(operation) => operation,
        Err(code) => {
            let _ = reply.try_send(Response::error(code));
            return;
        }
    };
    let controller = view.controller();
    let core = view.webview();
    let source = core.clone();
    let root_url = url.to_owned();
    let scope = access.as_ref().map(|a| a.scope);
    let minimized = access.as_ref().is_some_and(|a| a.minimized);
    let overlay = access.as_ref().map(|a| a.overlay.clone());
    let guard: Guard = Rc::new(move || {
        let mut visible = BOOL::default();
        let mut url = PWSTR::null();
        // SAFETY: the controller and callback belong to the UI thread.
        Instant::now() < deadline
            && access.as_ref().is_none_or(|a| (a.allowed)())
            && unsafe { controller.IsVisible(&mut visible) }.is_ok()
            && visible.as_bool()
            && unsafe { source.Source(&mut url) }.is_ok()
            && take_pwstr(url) == root_url
    });
    let request = Rc::new(Execution {
        core,
        guard,
        scope,
        minimized,
        overlay,
        deadline,
        reply,
    });
    if frame.is_none() && !matches!(operation, Operation::Frames) {
        request.execute(None, url, operation);
        return;
    }
    let root_url = url.to_owned();
    frames.catalog(
        &request.core,
        request.guard.clone(),
        Rc::new({
            let request = request.clone();
            move |catalog| {
                let Some(catalog) = catalog else {
                    request.finish(Err(request.unavailable()));
                    return;
                };
                if catalog.root.url != root_url {
                    request.finish(Err("page_changed"));
                    return;
                }
                if matches!(operation, Operation::Frames) {
                    request.finish(Ok(catalog.listing()));
                    return;
                }
                let frame = catalog.frames.values().find(|candidate| {
                    candidate.id != catalog.root.id
                        && frame.as_deref() == Some(&candidate.reference())
                        && candidate.is_web()
                });
                let Some(frame) = frame else {
                    request.finish(Err("stale_frame"));
                    return;
                };
                request.execute(Some(frame), &frame.url, operation.clone());
            }
        }),
    );
}

struct Execution {
    core: ICoreWebView2,
    guard: Guard,
    scope: Option<Uuid>,
    minimized: bool,
    overlay: Option<Value>,
    deadline: Instant,
    reply: SyncSender<Response>,
}

impl Execution {
    fn execute(self: &Rc<Self>, frame: Option<&Frame>, url: &str, operation: Operation) {
        let Operation::Script { mut params, input } = operation else {
            return;
        };
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        let expires = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .saturating_add(remaining)
            .as_millis() as u64;
        params["url"] = json!(url);
        params["expires"] = json!(expires);
        params["minimized"] = json!(self.minimized);
        params["scope"] = json!(self.scope.map(|scope| scope.to_string()));
        let input_session = frame.and_then(|frame| frame.session.clone());
        let request = self.clone();
        let reply: Reply = Rc::new(move |result| {
            let Some(mut value) = result else {
                request.finish(Err(request.unavailable()));
                return;
            };
            let result = decode_result(&mut value);
            if let (Ok(_), Some(input)) = (&result, &input) {
                let done = request.clone();
                input.clone().send(
                    &request.core,
                    input_session.clone(),
                    request.guard.clone(),
                    Rc::new(move |result| {
                        done.finish(result.ok_or(if Instant::now() >= done.deadline {
                            "timeout"
                        } else {
                            "input_rejected"
                        }));
                    }),
                );
            } else {
                request.finish(result);
            }
        });
        let mut expression = format!("({SCRIPT})({params})");
        if let Some(config) = &self.overlay {
            let show = format!("({OVERLAY})({config});");
            // Only the top document owns the activity overlay. A child frame has its
            // own snapshot and viewport, so never run its element script in the root.
            if frame.is_some() {
                let guard = self.guard.clone();
                web_script::evaluate(&self.core, WORLD, show, move || guard(), Rc::new(|_| {}));
            } else if !self.minimized && matches!(params["op"].as_str(), Some("click" | "fill")) {
                // Re-enter through the native guard after the animation. A revoked
                // grant must never commit a click queued before Escape.
                params["prepare"] = json!(true);
                let preview = format!("{show}({SCRIPT})({params})");
                let request = self.clone();
                let guard = self.guard.clone();
                let prepared: Reply = Rc::new(move |result| {
                    if !result.as_ref().is_some_and(|v| v["result"].is_object()) {
                        reply(result);
                        return;
                    }
                    let guard = request.guard.clone();
                    let done = reply.clone();
                    web_script::evaluate(&request.core, WORLD, expression.clone(), move || guard(),
                        Rc::new(move |mut result| {
                            // Preparation may already have scrolled. Don't replay it.
                            if let Some(v) = result.as_mut().filter(|v| v["error"] == "tab_not_visible") {
                                v["error"] = json!("page_changed");
                            }
                            done(result);
                        }));
                });
                web_script::evaluate(&self.core, WORLD, preview, move || guard(), prepared);
                return;
            } else {
                expression.insert_str(0, &show);
            }
        }
        if let Some(frame) = frame {
            web_script::evaluate_frame(
                &self.core,
                FrameTarget {
                    session: frame.session.as_deref(),
                    id: &frame.id,
                    loader: Some(&frame.loader),
                },
                WORLD,
                expression,
                self.guard.clone(),
                reply,
            );
        } else {
            let guard = self.guard.clone();
            web_script::evaluate(&self.core, WORLD, expression, move || guard(), reply);
        }
    }

    fn unavailable(&self) -> &'static str {
        if Instant::now() >= self.deadline {
            "timeout"
        } else {
            "page_unavailable"
        }
    }

    fn finish(&self, result: Result<Value, &'static str>) {
        let _ = self
            .reply
            .try_send(result.map_or_else(Response::error, Response::ok));
    }
}

#[derive(Clone)]
enum Operation {
    Frames,
    Script {
        params: Value,
        input: Option<Rc<Input>>,
    },
}

impl Operation {
    fn script(params: Value) -> Self {
        Self::Script {
            params,
            input: None,
        }
    }
}

fn parameters(command: PageCommand) -> Result<Operation, &'static str> {
    let (snapshot, element, mut params) = match command {
        PageCommand::Frames { .. } => return Ok(Operation::Frames),
        PageCommand::Key {
            snapshot,
            element,
            key,
            modifiers,
            ..
        } => {
            if element == Some(0) {
                return Err("invalid_element");
            }
            let snapshot = Uuid::parse_str(&snapshot).map_err(|_| "invalid_element")?;
            return Ok(Operation::Script {
                params: json!({"op": "key", "snapshot": snapshot.to_string(), "element": element}),
                input: Some(Rc::new(Input::key(&key, &modifiers)?)),
            });
        }
        PageCommand::Pointer {
            snapshot, event, ..
        } => {
            let snapshot = Uuid::parse_str(&snapshot).map_err(|_| "invalid_element")?;
            let press_count = match event {
                PointerEvent::Click { button: PointerButton::Left, .. } | PointerEvent::Drag { .. } => 1,
                PointerEvent::DoubleClick { .. } => 2,
                _ => 0,
            };
            let (input, points) = Input::pointer(event)?;
            return Ok(Operation::Script {
                params: json!({"op": "pointer", "snapshot": snapshot.to_string(),
                    "points": points, "pressCount": press_count}),
                input: Some(Rc::new(input)),
            });
        }
        PageCommand::Snapshot { offset, .. } => {
            return Ok(Operation::script(
                json!({"op": "snapshot", "snapshot": Uuid::new_v4().to_string(), "offset": offset}),
            ));
        }
        PageCommand::Click {
            snapshot, element, ..
        } => (snapshot, element, json!({"op": "click"})),
        PageCommand::Fill {
            snapshot,
            element,
            text,
            ..
        } => {
            if text.len() > MAX_FILL_BYTES {
                return Err("text_too_large");
            }
            let snapshot = Uuid::parse_str(&snapshot).map_err(|_| "invalid_element")?;
            if element == 0 {
                return Err("invalid_element");
            }
            return Ok(Operation::Script {
                params: json!({"op": "fill", "snapshot": snapshot.to_string(), "element": element, "text": text}),
                input: Some(Rc::new(Input::fill(&text))),
            });
        }
        PageCommand::Scroll { dx, dy, .. } => {
            if dx.unsigned_abs() > MAX_SCROLL || dy.unsigned_abs() > MAX_SCROLL {
                return Err("invalid_scroll");
            }
            return Ok(Operation::script(
                json!({"op": "scroll", "dx": dx, "dy": dy}),
            ));
        }
        PageCommand::Options {
            snapshot,
            element,
            offset,
            ..
        } => (
            snapshot,
            element,
            json!({"op": "options", "offset": offset}),
        ),
        PageCommand::Select {
            snapshot,
            element,
            mut options,
            ..
        } => {
            if options.len() > MAX_SELECTED_OPTIONS || options.contains(&0) {
                return Err("invalid_options");
            }
            options.sort_unstable();
            if options.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err("invalid_options");
            }
            (
                snapshot,
                element,
                json!({"op": "select", "options": options}),
            )
        }
    };
    let snapshot = Uuid::parse_str(&snapshot).map_err(|_| "invalid_element")?;
    if element == 0 {
        return Err("invalid_element");
    }
    params["snapshot"] = json!(snapshot.to_string());
    params["element"] = json!(element);
    Ok(Operation::script(params))
}

fn decode_result(value: &mut Value) -> Result<Value, &'static str> {
    match value.get("error").and_then(Value::as_str) {
        Some("page_changed") => Err("page_changed"),
        Some("page_not_ready") => Err("page_not_ready"),
        Some("tab_not_visible") => Err("tab_not_visible"),
        Some("frame_not_visible") => Err("frame_not_visible"),
        Some("stale_snapshot") => Err("stale_snapshot"),
        Some("stale_frame") => Err("stale_frame"),
        Some("stale_element") => Err("stale_element"),
        Some("element_not_found") => Err("element_not_found"),
        Some("unsupported_element") => Err("unsupported_element"),
        Some("edit_rejected") => Err("edit_rejected"),
        Some("invalid_options") => Err("invalid_options"),
        Some("stale_option") => Err("stale_option"),
        Some("focus_rejected") => Err("focus_rejected"),
        Some("pointer_outside_viewport") => Err("pointer_outside_viewport"),
        Some("timeout") => Err("timeout"),
        None if value["result"].is_object() => Ok(value["result"].take()),
        _ => Err("page_unavailable"),
    }
}
