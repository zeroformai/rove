//! Native resize borders, titlebar dragging and caption buttons.
//! WebView2 owns descendant HWNDs on other threads. Instead of subclassing those
//! windows, cover the borders/buttons with an almost transparent input surface.
//! The UI paints the entire background. Forward resize drags directly to the root.
//! Minimize, maximize, and close stay on this surface: falling through to the
//! WebView underneath swallows the button release, so the root never sees it.
//! No synthetic layout flyout.
use crate::model::{CaptionPresentation, Rect};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT,
                TRACKMOUSEEVENT,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};
const SUBCLASS: usize = 0x524f5645;
const SURFACE_SUBCLASS: usize = SUBCLASS + 1;
const RESIZE_BORDER: f64 = 6.;
const RESIZE_CORNER: f64 = 12.;
/// Logical pixels the restored frame reserves for resizing. Maximized windows
/// have no strip, so the toolbar can sit flush with the top.
pub(crate) fn chrome_inset(maximized: bool) -> f64 {
    if maximized { 0. } else { RESIZE_BORDER }
}
// UxTheme's private frame-paint messages are also suppressed by Chromium's
// custom frame (ui/views/win/hwnd_message_handler.cc). USER32 can send these
// while tracking caption hover even when the window has no standard frame.
const WM_NCUAHDRAWCAPTION: u32 = 0x00ae;
const WM_NCUAHDRAWFRAME: u32 = 0x00af;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Minimize,
    Maximize,
    Close,
}
impl Button {
    const ALL: [Self; 3] = [Self::Minimize, Self::Maximize, Self::Close];
    fn rect(self, maximize: RECT) -> RECT {
        // The DOM reports the middle of three equally sized, adjacent buttons.
        let offset = match self {
            Self::Minimize => maximize.left - maximize.right,
            Self::Maximize => 0,
            Self::Close => maximize.right - maximize.left,
        };
        RECT {
            left: maximize.left + offset,
            right: maximize.right + offset,
            ..maximize
        }
    }
    fn hit(self) -> u32 {
        match self {
            Self::Minimize => HTMINBUTTON,
            Self::Maximize => HTMAXBUTTON,
            Self::Close => HTCLOSE,
        }
    }
    fn command(self, maximized: bool) -> u32 {
        match self {
            Self::Minimize => SC_MINIMIZE,
            Self::Maximize if maximized => SC_RESTORE,
            Self::Maximize => SC_MAXIMIZE,
            Self::Close => SC_CLOSE,
        }
    }
}
fn button_at(maximize: RECT, point: POINT) -> Option<Button> {
    Button::ALL
        .into_iter()
        .find(|button| contains(button.rect(maximize), point))
}
fn button_bounds(maximize: RECT) -> RECT {
    RECT {
        left: Button::Minimize.rect(maximize).left,
        right: Button::Close.rect(maximize).right,
        ..maximize
    }
}
#[derive(Clone, Copy)]
struct Anchor {
    inset: f64,
    left_aligned: bool,
    top: f64,
    width: f64,
    height: f64,
}
#[derive(Clone, Copy)]
struct Palette {
    hover: [u8; 4],
    foreground: [u8; 4],
}
const MOTION_TIMER: usize = 0x524f564d;

#[derive(Clone, Copy)]
struct Tween {
    start: Instant,
    from: f64,
    to: f64,
    duration: f64,
}
impl Tween {
    fn settled(value: f64, now: Instant) -> Self {
        Self { start: now, from: value, to: value, duration: 0. }
    }
    fn sample(&self, now: Instant) -> f64 {
        let elapsed = now.duration_since(self.start).as_secs_f64();
        if elapsed >= self.duration { return self.to; }
        self.to + (self.from - self.to) * (1. - elapsed / self.duration).powi(3)
    }
    fn target(&mut self, to: f64, seconds: f64, now: Instant) -> f64 {
        let value = self.sample(now);
        if self.to != to {
            *self = Self { start: now, from: value, to, duration: seconds };
        }
        value
    }
}

#[derive(Clone, Copy)]
struct Motion {
    restore: Tween,
    press: [Tween; 3],
    hover: [Tween; 3],
}
impl Motion {
    fn new(maximized: bool, now: Instant) -> Self {
        Self {
            restore: Tween::settled(maximized as u8 as f64, now),
            press: [Tween::settled(1., now); 3],
            hover: [Tween::settled(0., now); 3],
        }
    }
    fn hover(&mut self, hot: Option<Button>, animate: bool, now: Instant) -> ([f64; 3], bool) {
        let mut running = false;
        let levels = std::array::from_fn(|i| {
            let tween = &mut self.hover[i];
            let target = if hot == Some(Button::ALL[i]) { 1. } else { 0. };
            if !animate {
                *tween = Tween::settled(target, now);
            }
            let level = tween.target(target, 0.15, now);
            running |= level != target;
            level
        });
        (levels, running)
    }
    fn sample(&mut self, maximized: bool, down: Option<Button>, now: Instant) -> (f64, [f64; 3], bool) {
        let restore = self.restore.target(maximized as u8 as f64, 0.2, now);
        let mut running = restore != self.restore.to;
        let scales = std::array::from_fn(|i| {
            let tween = &mut self.press[i];
            let pressed = down == Some(Button::ALL[i]);
            let mut value = if pressed {
                tween.target(0.72, 0.053, now)
            } else {
                tween.target(1., 0.187, now)
            };
            // A quick click can finish before the first timer tick.
            if pressed && value > 0.93 {
                value = 0.93;
                tween.from = value;
            }
            running |= value != tween.to;
            value
        });
        (restore, scales, running)
    }
}
struct State {
    frame: crate::frame::WindowFrame,
    surface: Cell<HWND>,
    rect: Cell<RECT>,
    anchor: Cell<Option<Anchor>>,
    drag_regions: RefCell<Vec<[f64; 4]>>,
    palette: Cell<Palette>,
    presentation: Cell<CaptionPresentation>,
    hot: Cell<Option<Button>>,
    pressed: Cell<Option<Button>>,
    motion: Cell<Option<Motion>>,
    timer: Cell<bool>,
    reduce_motion: Cell<bool>,
    disable_hover_motion: Cell<bool>,
    scale: Cell<f64>,
    cut: Cell<Option<[i32; 7]>>,
    layer: RefCell<Option<CaptionBitmap>>,
    #[cfg(test)]
    paint_count: Cell<usize>,
    #[cfg(test)]
    close_count: Cell<usize>,
    /// Record WM_SYSCOMMAND without entering the modal move/resize loop.
    #[cfg(test)]
    capture_commands: Cell<bool>,
    #[cfg(test)]
    posted_command: Cell<u32>,
}
pub struct Caption {
    root: HWND,
    ui: HWND,
    state: Box<State>,
}
fn message_point(lparam: LPARAM) -> POINT {
    POINT {
        x: (lparam.0 as u16 as i16) as i32,
        y: ((lparam.0 >> 16) as u16 as i16) as i32,
    }
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn resize_hit(bounds: RECT, p: POINT, scale: f64) -> Option<u32> {
    if !contains(bounds, p) {
        return None;
    }
    let border = (RESIZE_BORDER * scale).round() as i32;
    let corner = (RESIZE_CORNER * scale).round() as i32;
    let left = p.x < bounds.left + border;
    let right = p.x >= bounds.right - border;
    let top = p.y < bounds.top + border;
    let bottom = p.y >= bounds.bottom - border;
    if !left && !right && !top && !bottom {
        return None;
    }
    Some(
        match (
            p.x < bounds.left + corner,
            p.x >= bounds.right - corner,
            p.y < bounds.top + corner,
            p.y >= bounds.bottom - corner,
        ) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            _ if left => HTLEFT,
            _ if right => HTRIGHT,
            _ if top => HTTOP,
            _ => HTBOTTOM,
        },
    )
}

// Regions remain ours until SetWindowRgn successfully transfers ownership.
struct Region(HRGN);
impl Region {
    fn new(bounds: RECT) -> Result<Self> {
        let region = unsafe { CreateRectRgn(bounds.left, bounds.top, bounds.right, bounds.bottom) };
        if region.0.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(region))
        }
    }
    fn install(mut self, hwnd: HWND) -> Result<()> {
        if unsafe { SetWindowRgn(hwnd, Some(self.0), true) } == 0 {
            return Err(Error::from_thread());
        }
        self.0 = HRGN::default();
        Ok(())
    }
}
impl Drop for Region {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}
impl Caption {
    pub fn new(root: HWND, ui: HWND) -> Result<Self> {
        let state = Box::new(State {
            frame: crate::frame::WindowFrame::new(root)?,
            surface: Cell::new(HWND::default()),
            rect: Cell::new(RECT::default()),
            anchor: Cell::new(None),
            drag_regions: RefCell::new(Vec::new()),
            palette: Cell::new(Palette {
                hover: [255, 255, 255, 98],
                foreground: [0, 0, 0, 158],
            }),
            hot: Cell::new(None),
            pressed: Cell::new(None),
            motion: Cell::new(None),
            timer: Cell::new(false),
            reduce_motion: Cell::new(false),
            disable_hover_motion: Cell::new(false),
            presentation: Cell::new(CaptionPresentation::default()),
            scale: Cell::new(1.),
            cut: Cell::new(None),
            layer: RefCell::new(None),
            #[cfg(test)]
            paint_count: Cell::new(0),
            #[cfg(test)]
            close_count: Cell::new(0),
            #[cfg(test)]
            capture_commands: Cell::new(false),
            #[cfg(test)]
            posted_command: Cell::new(0),
        });
        // This same-thread owned surface covers the borders, buttons and drag regions.
        // Keep resize hits here: HTTRANSPARENT can send them to WebView2 instead
        // of the root when the UI child covers the entire client area.
        // Caption buttons stay HTCLIENT: WebView2 swallows a release that falls
        // through, and no asynchronous drag IPC is needed. A top-level layered
        // surface remains visible over a non-redirected root.
        let surface = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(root),
                None,
                None,
                None,
            )?
        };
        state.surface.set(surface);
        // SAFETY: Box address is stable; it outlives both subclasses and HWNDs.
        if !unsafe {
            SetWindowSubclass(
                root,
                Some(procedure),
                SUBCLASS,
                (&*state as *const State) as usize,
            )
        }
        .as_bool()
            || !unsafe {
                SetWindowSubclass(
                    surface,
                    Some(procedure),
                    SURFACE_SUBCLASS,
                    (&*state as *const State) as usize,
                )
            }
            .as_bool()
        {
            unsafe {
                let _ = RemoveWindowSubclass(root, Some(procedure), SUBCLASS);
                let _ = DestroyWindow(surface);
            }
            return Err(Error::from_thread());
        }
        let caption = Self { root, ui, state };
        unsafe {
            // winit keeps WS_CAPTION even with decorations(false), extending the
            // client area over it via WM_NCCALCSIZE. USER32 can still draw that
            // hidden caption directly on activation/title/style changes, without
            // sending WM_NCPAINT. Remove the source of those legacy buttons while
            // retaining WS_THICKFRAME, WS_SYSMENU and the minimize/maximize bits.
            let style = GetWindowLongPtrW(root, GWL_STYLE);
            if style & WS_CAPTION.0 as isize != 0 {
                if SetWindowLongPtrW(root, GWL_STYLE, style & !(WS_CAPTION.0 as isize)) == 0 {
                    return Err(Error::from_thread());
                }
                SetWindowPos(
                    root,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                )?;
            }
        }
        Ok(caption)
    }
    /// Own dragging here instead of WebView2's CSS app-region child HWNDs.
    /// Updating those HWNDs during navigation can hang inside SetWindowPos.
    pub fn set_drag_regions(&self, regions: &[Rect]) {
        if regions.len() > 32 || !regions.iter().all(|r| r.valid() && r.y + r.height <= 64.) {
            return;
        }
        let next: Vec<_> = regions.iter().map(|r| [r.x, r.y, r.width, r.height]).collect();
        if *self.state.drag_regions.borrow() != next {
            *self.state.drag_regions.borrow_mut() = next;
            self.state.cut.set(None);
        }
    }
    /// Let the WebView own the moving titlebar until the next update. An empty
    /// anchor clears both the old ink and hit targets, keeping the resize rim.
    pub fn suspend_controls(&self, scale: f64) -> Result<()> {
        self.state.anchor.set(None);
        self.state.hot.set(None);
        if self.state.pressed.take().is_some() {
            unsafe { let _ = ReleaseCapture(); }
        }
        self.state.motion.set(None);
        self.set_drag_regions(&[]);
        self.refresh(scale)
    }
    pub fn update(
        &self,
        rect: Rect,
        viewport_width: f64,
        anchor_left: bool,
        _background: [u8; 4],
        hover: [u8; 4],
        foreground: [u8; 4],
        scale: f64,
    ) -> Result<()> {
        if !rect.valid()
            || !viewport_width.is_finite()
            || rect.width < 20.
            || rect.width > 100.
            || rect.height < 16.
            || rect.height > 64.
            || rect.y > 16.
            // The Library slides the entire titlebar past the client edge.
            || rect.x + rect.width > viewport_width + crate::model::MAX_LIBRARY_SHIFT
        {
            return Ok(());
        }
        if self.state.anchor.get().is_some_and(|anchor| anchor.left_aligned != anchor_left) {
            self.state.hot.set(None);
            self.state.pressed.set(None);
        }
        self.state.anchor.set(Some(Anchor {
            inset: if anchor_left { rect.x } else { viewport_width - rect.x - rect.width },
            left_aligned: anchor_left,
            top: rect.y,
            width: rect.width,
            height: rect.height,
        }));
        self.state.palette.set(Palette {
            hover,
            foreground,
        });
        self.refresh(scale)
    }
    pub fn set_motion_preferences(&self, reduce: bool, disable_hover: bool) {
        self.state.reduce_motion.set(reduce);
        self.state.disable_hover_motion.set(disable_hover);
    }
    pub fn set_presentation(&self, value: CaptionPresentation) {
        self.state.presentation.set(CaptionPresentation {
            scale: value.scale.clamp(0.1, 1.25),
            opacity: value.opacity.clamp(0., 1.),
        });
    }
    pub fn set_fullscreen(&self, fullscreen: bool) {
        self.state.frame.set_fullscreen(self.root, fullscreen);
        if fullscreen {
            self.state.hot.set(None);
            self.state.pressed.set(None);
            unsafe { position_surface(self.root, &self.state); }
        }
    }

    pub fn restore_maximized_bounds(&self) -> Result<()> {
        // Winit restores the maximized client area, but Windows can keep the
        // fullscreen outer bounds if the window still has WS_MAXIMIZE.
        if unsafe { IsZoomed(self.root) }.as_bool() {
            if let Some(monitor) = monitor_info(self.root) {
                let work = monitor.rcWork;
                let mut bounds = RECT::default();
                unsafe {
                    GetWindowRect(self.root, &mut bounds)?;
                    if bounds != work {
                        SetWindowPos(self.root, None, work.left, work.top,
                            work.right - work.left, work.bottom - work.top,
                            SWP_NOACTIVATE | SWP_NOZORDER)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn refresh(&self, scale: f64) -> Result<()> {
        self.state.scale.set(scale);
        self.state.frame.refresh(self.root, scale)?;
        if self.state.frame.is_fullscreen() { return Ok(()); }
        let mut client = RECT::default();
        unsafe {
            GetClientRect(self.ui, &mut client)?;
        }
        let rect = self
            .state
            .anchor
            .get()
            .map(|a| {
                let width = (a.width * scale).round() as i32;
                let inset = (a.inset * scale).round() as i32;
                let left = if a.left_aligned { inset } else { client.right - inset - width };
                RECT {
                    left,
                    right: left + width,
                    top: (a.top * scale).round() as i32,
                    bottom: ((a.top + a.height) * scale).round() as i32,
                }
            })
            .unwrap_or_default();
        let border = if unsafe { IsZoomed(self.root) }.as_bool() {
            0
        } else {
            (RESIZE_BORDER * scale).round() as i32
        };
        self.state.rect.set(rect);
        let key = [
            client.right,
            client.bottom,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            border,
        ];
        if self.state.cut.get() != Some(key) {
            let interior = Region::new(RECT {
                left: border,
                top: border,
                right: (client.right - border).max(border),
                bottom: (client.bottom - border).max(border),
            })?;
            // Include all three controls in the input/ink surface, including
            // the portions that overlap the resize strip.
            let button = Region::new(button_bounds(rect))?;
            let surface = Region::new(client)?;
            unsafe {
                if CombineRgn(Some(interior.0), Some(interior.0), Some(button.0), RGN_DIFF).0 == 0
                    || CombineRgn(Some(surface.0), Some(surface.0), Some(interior.0), RGN_DIFF).0
                        == 0
                {
                    return Err(Error::from_thread());
                }
                for [x, y, width, height] in self.state.drag_regions.borrow().iter().copied() {
                    let drag = Region::new(RECT {
                        left: (x * scale).round() as i32,
                        top: (y * scale).round() as i32,
                        right: (((x + width) * scale).round() as i32).min(client.right),
                        bottom: (((y + height) * scale).round() as i32).min(client.bottom),
                    })?;
                    if CombineRgn(Some(surface.0), Some(surface.0), Some(drag.0), RGN_OR).0 == 0 {
                        return Err(Error::from_thread());
                    }
                }
                // This owned overlay is not clipped by its owner's DWM frame.
                // Limit hover fills to the same outline, also on the fallback.
                let radius = if border == 0 { 0 } else { (self.radius() * scale).round() as i32 };
                let outline = Region(CreateRoundRectRgn(0, 0, client.right + 1, client.bottom + 1, radius * 2, radius * 2));
                if outline.0.0.is_null() || CombineRgn(Some(surface.0), Some(surface.0), Some(outline.0), RGN_AND).0 == 0 {
                    return Err(Error::from_thread());
                }
            }
            // Keep the WebView full size so gradients/grain continue all the
            // way to the frame and underneath the transparent caption ink.
            surface.install(self.state.surface.get())?;
            self.state.cut.set(Some(key));
        }
        unsafe {
            let mut window_bounds = RECT::default();
            GetWindowRect(self.root, &mut window_bounds)?;
            SetWindowPos(
                self.state.surface.get(),
                None,
                window_bounds.left,
                window_bounds.top,
                client.right,
                client.bottom,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            paint_layered(
                self.state.surface.get(),
                client,
                &self.state,
                IsZoomed(self.root).as_bool(),
            )?;
            position_surface(self.root, &self.state);
            // UpdateLayeredWindow already presented the entire new bitmap.
            // Consume damage from resizing the surface without painting it twice.
            let _ = ValidateRect(Some(self.state.surface.get()), None);
        }
        Ok(())
    }
    pub fn radius(&self) -> f64 {
        self.state.frame.radius()
    }
}
impl Drop for Caption {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.root, Some(procedure), SUBCLASS);
            let _ =
                RemoveWindowSubclass(self.state.surface.get(), Some(procedure), SURFACE_SUBCLASS);
            let _ = DestroyWindow(self.state.surface.get());
            let _ = SetWindowRgn(self.ui, None, true);
        }
    }
}
fn resize_at(s: &State, hwnd: HWND, point: POINT) -> Option<u32> {
    if s.frame.is_fullscreen() || unsafe { IsZoomed(command_root(s, hwnd)).as_bool() } {
        return None;
    }
    let mut bounds = RECT::default();
    unsafe { GetClientRect(hwnd, &mut bounds) }.ok()?;
    resize_hit(bounds, point, s.scale.get())
}
fn surface_button(s: &State, point: POINT) -> Option<Button> {
    if resize_at(s, s.surface.get(), point).is_some() {
        return None;
    }
    button_at(s.rect.get(), point)
}
fn drag_owns_point(s: &State, point: POINT) -> bool {
    let scale = s.scale.get();
    let x = point.x as f64 / scale;
    let y = point.y as f64 / scale;
    s.drag_regions.borrow().iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
}
unsafe fn command_root(s: &State, hwnd: HWND) -> HWND {
    if hwnd == s.surface.get() {
        GetParent(hwnd).unwrap_or(hwnd)
    } else {
        hwnd
    }
}
unsafe fn issue_button(root: HWND, button: Button) {
    if button == Button::Close {
        // winit turns WM_CLOSE into CloseRequested, the same path Alt+F4 uses.
        let _ = PostMessageW(Some(root), WM_CLOSE, WPARAM(0), LPARAM(0));
        return;
    }
    let command = button.command(IsZoomed(root).as_bool());
    let _ = PostMessageW(Some(root), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0));
}
fn monitor_info(hwnd: HWND) -> Option<MONITORINFO> {
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor) }
        .as_bool().then_some(monitor)
}

fn startup_bounds(work: RECT, window: RECT) -> RECT {
    let width = (window.right - window.left).min(work.right - work.left);
    let height = (window.bottom - window.top).min(work.bottom - work.top);
    let left = work.left + (work.right - work.left - width) / 2;
    let top = work.top + (work.bottom - work.top - height) / 2;
    RECT { left, top, right: left + width, bottom: top + height }
}

/// Position the hidden window before sizing its WebViews. Both rectangles
/// already use screen pixels, including the monitor's DPI scaling.
pub(crate) fn center_on_startup(hwnd: HWND) {
    let Some(monitor) = monitor_info(hwnd) else { return };
    let mut window = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut window).is_err() { return; }
        let bounds = startup_bounds(monitor.rcWork, window);
        let _ = SetWindowPos(
            hwnd, None, bounds.left, bounds.top,
            bounds.right - bounds.left, bounds.bottom - bounds.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: this pointer comes from Caption::new and is removed before Box drop.
    let s = &*(data as *const State);
    match msg {
        WM_NCCALCSIZE if hwnd != s.surface.get() && s.frame.is_fullscreen() => {
            // A previously maximized window may still carry WS_MAXIMIZE.
            // Its fullscreen client must use the monitor bounds including the taskbar area.
            return LRESULT(0);
        }
        WM_NCHITTEST if hwnd != s.surface.get() && s.frame.is_fullscreen() => {
            return LRESULT(HTCLIENT as isize);
        }
        WM_GETMINMAXINFO if hwnd != s.surface.get() && lparam.0 != 0 => {
            // Keep winit's minimum/maximum tracking sizes, then constrain the
            // outer HWND as well as its client area. Without WS_CAPTION,
            // USER32 otherwise maximizes over the taskbar; winit only adjusts
            // the client rectangle in WM_NCCALCSIZE, leaving a black frame there.
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            if let Some(monitor) = monitor_info(hwnd) {
                let limits = &mut *(lparam.0 as *mut MINMAXINFO);
                limits.ptMaxPosition = POINT {
                    x: monitor.rcWork.left - monitor.rcMonitor.left,
                    y: monitor.rcWork.top - monitor.rcMonitor.top,
                };
                limits.ptMaxSize = POINT {
                    x: monitor.rcWork.right - monitor.rcWork.left,
                    y: monitor.rcWork.bottom - monitor.rcWork.top,
                };
            }
            return result;
        }
        WM_STYLECHANGING if hwnd != s.surface.get() && wparam.0 as i32 == GWL_STYLE.0 => {
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            if lparam.0 != 0 {
                // Showing, maximizing and changing resize/button availability
                // rebuild the style from winit's cached flags, including
                // WS_CAPTION. Filter every such update before Windows applies it.
                let styles = &mut *(lparam.0 as *mut STYLESTRUCT);
                styles.styleNew &= !WS_CAPTION.0;
            }
            return result;
        }
        WM_NCHITTEST => {
            let surface = hwnd == s.surface.get();
            let mut point = message_point(lparam);
            if ScreenToClient(hwnd, &mut point).as_bool() {
                if let Some(hit) = resize_at(s, hwnd, point) {
                    return LRESULT(hit as isize);
                }
                if let Some(button) = button_at(s.rect.get(), point) {
                    let hit = if surface { HTCLIENT } else { button.hit() };
                    return LRESULT(hit as isize);
                }
                if drag_owns_point(s, point) { return LRESULT(HTCAPTION as isize); }
            }
            if surface { return LRESULT(HTTRANSPARENT as isize); }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_NCRBUTTONUP
            if hwnd == s.surface.get()
                && matches!(wparam.0 as u32, HTCAPTION | HTSIZEFIRST..=HTSIZELAST) =>
        {
            // Let USER32 move, size or maximize the root with its native modal
            // loop. Preserve the hit code and original screen coordinates.
            return SendMessageW(command_root(s, hwnd), msg, Some(wparam), Some(lparam));
        }
        WM_NCMOUSEMOVE if hwnd != s.surface.get() => {
            let hot = Button::ALL
                .into_iter()
                .find(|button| button.hit() as usize == wparam.0);
            set_hot(s, hot);
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            // Keep the system's Snap tracking. The root has no WS_CAPTION, so
            // default processing cannot draw system buttons over our surface.
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        WM_NCMOUSELEAVE if hwnd != s.surface.get() => {
            set_hot(s, None);
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME if hwnd != s.surface.get() => {
            return LRESULT(0);
        }
        WM_NCLBUTTONDOWN if hwnd != s.surface.get() => {
            if let Some(button) = Button::ALL
                .into_iter()
                .find(|button| button.hit() as usize == wparam.0)
            {
                s.pressed.set(Some(button));
                s.hot.set(Some(button));
                let _ = SetCapture(hwnd);
                redraw_buttons(s);
                return LRESULT(0);
            }
        }
        WM_MOUSEMOVE if hwnd == s.surface.get() => {
            let point = message_point(lparam);
            let hot = if s.pressed.get().is_some() {
                s.pressed
                    .get()
                    .filter(|button| contains(button.rect(s.rect.get()), point))
            } else {
                surface_button(s, point)
            };
            set_hot(s, hot);
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            return LRESULT(0);
        }
        WM_MOUSELEAVE if hwnd == s.surface.get() && s.pressed.get().is_none() => {
            set_hot(s, None);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN if hwnd == s.surface.get() => {
            let point = message_point(lparam);
            if let Some(button) = surface_button(s, point) {
                s.pressed.set(Some(button));
                s.hot.set(Some(button));
                let _ = SetCapture(hwnd);
                redraw_buttons(s);
                return LRESULT(0);
            }
        }
        WM_MOUSEMOVE if hwnd != s.surface.get() && s.pressed.get().is_some() => {
            let point = message_point(lparam);
            let hot = s
                .pressed
                .get()
                .filter(|button| contains(button.rect(s.rect.get()), point));
            set_hot(s, hot);
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_NCLBUTTONUP
            if s.pressed.get().is_some() && (hwnd != s.surface.get() || msg == WM_LBUTTONUP) =>
        {
            let button = s.pressed.take().unwrap();
            let mut point = message_point(lparam);
            if msg == WM_NCLBUTTONUP && !ScreenToClient(hwnd, &mut point).as_bool() {
                point = POINT { x: i32::MIN, y: i32::MIN };
            }
            let inside = contains(button.rect(s.rect.get()), point);
            s.hot.set(inside.then_some(button));
            let _ = ReleaseCapture();
            redraw_buttons(s);
            if inside {
                issue_button(command_root(s, hwnd), button);
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if s.pressed.take().is_some() {
                s.hot.set(None);
                redraw_buttons(s);
            }
        }
        WM_TIMER if hwnd == s.surface.get() && wparam.0 == MOTION_TIMER => {
            if s.timer.get() { redraw_buttons(s); }
            return LRESULT(0);
        }
        #[cfg(test)]
        WM_CLOSE if hwnd != s.surface.get() => {
            s.close_count.set(s.close_count.get() + 1);
            return LRESULT(0);
        }
        #[cfg(test)]
        WM_SYSCOMMAND if hwnd != s.surface.get() && s.capture_commands.get() => {
            // Keep the low bits identifying the direction of SC_SIZE.
            s.posted_command.set(wparam.0 as u32);
            return LRESULT(0);
        }
        WM_NCACTIVATE if hwnd != s.surface.get() => {
            // Keep winit's activation/focus handling; -1 asks DefWindowProc to
            // update activation without repainting the standard non-client frame.
            let result = DefSubclassProc(hwnd, msg, wparam, LPARAM(-1));
            let _ = s.frame.refresh(hwnd, s.scale.get());
            return result;
        }
        // The host refreshes the caption after resizing the UI child. Painting
        // on WM_SIZE as well can still use the previous child dimensions.
        WM_WINDOWPOSCHANGED | WM_SHOWWINDOW if hwnd != s.surface.get() => {
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            let _ = s.frame.refresh(hwnd, s.scale.get());
            position_surface(hwnd, s);
            return result;
        }
        WM_PAINT => {
            if hwnd != s.surface.get() {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            let mut paint = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut paint);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            // A non-redirected root has no GDI backing store. Present this
            // owned surface explicitly, preserving the shell's alpha and hits.
            if let Err(error) = paint_layered(
                hwnd,
                r,
                s,
                GetParent(hwnd).is_ok_and(|root| IsZoomed(root).as_bool()),
            ) {
                eprintln!("Rove caption: {error}");
            }
            let _ = EndPaint(hwnd, &paint);
            return LRESULT(0);
        }
        WM_ERASEBKGND if hwnd == s.surface.get() => {
            // WM_PAINT supplies every pixel, including the resize strips.
            return LRESULT(1);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(procedure), subclass);
        }
        _ => {}
    }
    // Other non-client messages retain the window's normal handling.
    DefSubclassProc(hwnd, msg, wparam, lparam)
}
unsafe fn set_hot(s: &State, hot: Option<Button>) {
    if s.hot.replace(hot) != hot {
        redraw_buttons(s);
    }
}
unsafe fn motion_timer(s: &State, running: bool) {
    if running == s.timer.get() { return; }
    let hwnd = Some(s.surface.get());
    if running {
        s.timer.set(SetTimer(hwnd, MOTION_TIMER, 16, None) != 0);
    } else {
        let _ = KillTimer(hwnd, MOTION_TIMER);
        s.timer.set(false);
    }
}
unsafe fn redraw_buttons(s: &State) {
    let hwnd = s.surface.get();
    let Ok(root) = GetParent(hwnd) else { return; };
    let mut bounds = RECT::default();
    if GetClientRect(hwnd, &mut bounds).is_err() { return; }
    if let Err(error) = paint_frame(hwnd, bounds, s, IsZoomed(root).as_bool(), true) {
        motion_timer(s, false);
        eprintln!("Rove caption: {error}");
    }
}
// Reuse a top-down DIB for the native input surface and the caption glyphs.
struct CaptionBitmap {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    size: SIZE,
    buttons: RECT,
}
impl CaptionBitmap {
    unsafe fn new(size: SIZE) -> Result<Self> {
        let dc = CreateCompatibleDC(None);
        if dc.0.is_null() {
            return Err(Error::from_thread());
        }
        let mut result = Self {
            dc,
            bitmap: HBITMAP::default(),
            previous: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            size,
            buttons: RECT::default(),
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        result.bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        result.previous = SelectObject(dc, result.bitmap.into());
        result.bits = bits.cast();
        Ok(result)
    }
}
impl Drop for CaptionBitmap {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.0.is_null() {
                let _ = SelectObject(self.dc, self.previous);
                let _ = DeleteObject(self.bitmap.into());
            }
            let _ = DeleteDC(self.dc);
        }
    }
}
// Layered windows pass clicks through fully transparent pixels. The window
// region limits this one-alpha input surface to drag areas and resize edges.
const INPUT_PIXEL: u32 = 0x0100_0000;

// Composite straight RGBA ink onto a premultiplied BGRA surface.
fn blend(dst: u32, ink: [u8; 4], coverage: f64) -> u32 {
    let a = (ink[3] as f64 * coverage).round() as u32;
    let channel = |shift: u32, value: u8| {
        (value as u32 * a + ((dst >> shift) & 255) * (255 - a) + 127) / 255
    };
    channel(24, 255) << 24 | channel(16, ink[0]) << 16 | channel(8, ink[1]) << 8 | channel(0, ink[2])
}
unsafe fn paint_layered(hwnd: HWND, bounds: RECT, s: &State, maximized: bool) -> Result<()> {
    paint_frame(hwnd, bounds, s, maximized, false)
}

unsafe fn paint_frame(hwnd: HWND, bounds: RECT, s: &State, maximized: bool, buttons_only: bool) -> Result<()> {
    let size = SIZE { cx: bounds.right, cy: bounds.bottom };
    if size.cx <= 0 || size.cy <= 0 { return Ok(()); }
    let mut layer = s.layer.borrow_mut();
    let resized = layer.as_ref().is_none_or(|b| b.size.cx != size.cx || b.size.cy != size.cy);
    if resized { *layer = Some(CaptionBitmap::new(size)?); }
    let bitmap = layer.as_mut().unwrap();
    let mut dirty = button_bounds(s.rect.get());
    dirty.left = dirty.left.max(0);
    dirty.top = dirty.top.max(0);
    dirty.right = dirty.right.min(size.cx);
    dirty.bottom = dirty.bottom.min(size.cy);
    let moved = bitmap.buttons != dirty;
    let partial = buttons_only && !resized && !moved && dirty.left < dirty.right && dirty.top < dirty.bottom;
    let pixels = std::slice::from_raw_parts_mut(bitmap.bits, size.cx as usize * size.cy as usize);
    // Animation ticks only touch the three caption buttons. The HWND region
    // already clips the rest of this surface to the exact drag and resize strips.
    if resized {
        pixels.fill(INPUT_PIXEL);
    } else if moved {
        fill_button_rect(pixels, size, bitmap.buttons, INPUT_PIXEL);
    }
    bitmap.buttons = dirty;
    let now = Instant::now();
    let mut motion = s.motion.get().unwrap_or_else(|| Motion::new(maximized, now));
    let hot = s.hot.get();
    let down = s.pressed.get().filter(|button| hot == Some(*button));
    let (mut restore, mut scales, moving) = motion.sample(maximized, down, now);
    let (mut levels, fading) = motion.hover(hot, !s.disable_hover_motion.get(), now);
    let running = moving || fading;
    motion_timer(s, running && !s.reduce_motion.get());
    if s.reduce_motion.get() || (running && !s.timer.get()) {
        motion = Motion::new(maximized, now);
        restore = motion.restore.to;
        scales = [1.; 3];
        levels = motion.hover(hot, false, now).0;
    }
    s.motion.set(Some(motion));
    let palette = s.palette.get();
    // Keep native hit targets full size while the glyphs shrink and spring back.
    let presentation = s.presentation.get();
    for (i, button) in Button::ALL.into_iter().enumerate() {
        let rect = button.rect(s.rect.get());
        let level = levels[i];
        fill_button_rect(pixels, size, rect, INPUT_PIXEL);
        let mut ink = palette.foreground;
        if level > 0. {
            let color = if button == Button::Close {
                ink = ink.map(|c| (c as f64 + (255 - c) as f64 * level).round() as u8);
                [196, 43, 28, 255]
            } else {
                palette.hover
            };
            paint_hover(pixels, size, rect, s.scale.get(), color, level * presentation.opacity);
        }
        ink[3] = (ink[3] as f64 * presentation.opacity).round() as u8;
        paint_glyph(pixels, size, rect, button, restore, s.scale.get() * scales[i] * presentation.scale, ink);
    }
    let mut root_bounds = RECT::default();
    GetWindowRect(GetParent(hwnd)?, &mut root_bounds)?;
    let position = POINT { x: root_bounds.left, y: root_bounds.top };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindowIndirect(hwnd, &UPDATELAYEREDWINDOWINFO {
        cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
        pptDst: &position,
        psize: &size,
        hdcSrc: bitmap.dc,
        pptSrc: &POINT::default(),
        pblend: &blend,
        dwFlags: ULW_ALPHA,
        prcDirty: if partial { &dirty } else { std::ptr::null() },
        ..Default::default()
    }).ok()?;
    #[cfg(test)]
    s.paint_count.set(s.paint_count.get() + 1);
    Ok(())
}
unsafe fn position_surface(root: HWND, s: &State) {
    if s.frame.is_fullscreen() || !IsWindowVisible(root).as_bool() || IsIconic(root).as_bool() {
        motion_timer(s, false);
        s.motion.set(None);
        let _ = ShowWindow(s.surface.get(), SW_HIDE);
    } else {
        let mut bounds = RECT::default();
        if GetWindowRect(root, &mut bounds).is_ok() {
            let _ = SetWindowPos(
                s.surface.get(),
                None,
                bounds.left,
                bounds.top,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
    }
}

fn fill_button_rect(pixels: &mut [u32], size: SIZE, rect: RECT, color: u32) {
    let left = rect.left.clamp(0, size.cx);
    let right = rect.right.clamp(left, size.cx);
    for y in rect.top.max(0)..rect.bottom.min(size.cy) {
        let row = y * size.cx;
        pixels[(row + left) as usize..(row + right) as usize].fill(color);
    }
}

// Fill the middle of each scanline in one pass, antialiasing its two ends.
// Only the visible background is inset. The whole button remains clickable.
fn paint_hover(pixels: &mut [u32], size: SIZE, rect: RECT, scale: f64, color: [u8; 4], level: f64) {
    let cx = (rect.left + rect.right) as f64 * 0.5;
    let cy = (rect.top + rect.bottom) as f64 * 0.5;
    let half = |span: i32| (span as f64 * 0.5 - 2. * scale).min(18. * scale);
    let w = half(rect.right - rect.left);
    let h = half(rect.bottom - rect.top);
    let radius = (6. * scale).min(w).min(h);
    if radius <= 0. { return; }
    let solid = blend(0, color, level).max(INPUT_PIXEL);
    for y in (cy - h).floor().max(0.) as i32..(cy + h).ceil().min(size.cy as f64) as i32 {
        let dy = (y as f64 + 0.5 - cy).abs();
        let edge = (h + 0.5 - dy).clamp(0., 1.);
        let corner = (dy - h + radius).clamp(0., radius);
        let span = w - radius + (radius * radius - corner * corner).sqrt();
        let left = cx - span;
        let right = cx + span;
        let row = &mut pixels[(y * size.cx) as usize..((y + 1) * size.cx) as usize];
        let start = left.ceil().clamp(0., size.cx as f64) as usize;
        let end = right.floor().clamp(start as f64, size.cx as f64) as usize;
        let pixel = |coverage| blend(0, color, level * coverage).max(INPUT_PIXEL);
        row[start..end].fill(if edge == 1. { solid } else { pixel(edge) });
        if left > 0. && left < size.cx as f64 {
            row[start - 1] = pixel(edge * (start as f64 - left));
        }
        if right > 0. && right < size.cx as f64 {
            row[end] = pixel(edge * (right - end as f64));
        }
    }
}

// Distance to the stroke centerline in CSS pixels. Match Icon.vue's 20px
// viewport, round caps and 1.1-unit stroke without GDI's integer pen widths.
fn glyph_distance(button: Button, restore: f64, x: f64, y: f64) -> f64 {
    let square = |x: f64, y: f64, half: f64, radius: f64| {
        let u = x.abs() - half + radius;
        let v = y.abs() - half + radius;
        u.max(0.).hypot(v.max(0.)) + u.max(v).min(0.) - radius
    };
    match button {
        Button::Minimize => (x.abs() - 5.5).max(0.).hypot(y),
        Button::Close => {
            let end = ((x.abs() + y.abs()) * 0.5).min(5.);
            (x.abs() - end).hypot(y.abs() - end)
        }
        Button::Maximize if restore > 0. => {
            // Split one outline into two smaller, diagonally offset windows.
            let offset = 1.5 * restore;
            let half = 5.25 - 1.25 * restore;
            let radius = 2.5 - 0.7 * restore;
            let front = square(x + offset, y - offset, half, radius);
            let back = square(x - offset, y + offset, half, radius);
            // The front window hides the rear outline inside it.
            front.abs().min(back.abs().max(-front))
        }
        Button::Maximize => square(x, y, 5.25, 2.5).abs(),
    }
}

fn paint_glyph(
    pixels: &mut [u32], size: SIZE, rect: RECT, button: Button,
    restore: f64, scale: f64, ink: [u8; 4],
) {
    let cx = (rect.left + rect.right) as f64 * 0.5;
    let cy = (rect.top + rect.bottom) as f64 * 0.5;
    let extent = (7. * scale).ceil() as i32 + 1;
    let left = rect.left.max(0).max(cx as i32 - extent);
    let right = rect.right.min(size.cx).min(cx as i32 + extent);
    let top = rect.top.max(0).max(cy as i32 - extent);
    let bottom = rect.bottom.min(size.cy).min(cy as i32 + extent);
    let half_stroke = 1.1 * 20. / 16. / 2.;
    for y in top..bottom {
        for x in left..right {
            let dx = (x as f64 + 0.5 - cx) / scale;
            let dy = (y as f64 + 0.5 - cy) / scale;
            let distance = glyph_distance(button, restore, dx, dy);
            let coverage = ((half_stroke - distance) * scale + 0.5).clamp(0., 1.);
            if coverage > 0. {
                let pixel = &mut pixels[(y * size.cx + x) as usize];
                *pixel = blend(*pixel, ink, coverage);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_centers_above_taskbar_and_fits_smaller_secondary_displays() {
        let window = RECT { left: 196, top: 196, right: 2756, bottom: 1836 };
        let work = RECT { left: 0, top: 0, right: 2880, bottom: 1704 };
        assert_eq!(startup_bounds(work, window),
            RECT { left: 160, top: 32, right: 2720, bottom: 1672 });

        let secondary = RECT { left: -1920, top: 48, right: 0, bottom: 1080 };
        assert_eq!(startup_bounds(secondary, window), secondary);
        let small = RECT { left: 0, top: 0, right: 1280, bottom: 820 };
        assert_eq!(startup_bounds(secondary, small),
            RECT { left: -1600, top: 154, right: -320, bottom: 974 });
    }
    #[test]
    fn startup_positions_hidden_window_in_monitor_work_area() -> Result<()> {
        unsafe {
            let root = CreateWindowExW(
                WINDOW_EX_STYLE::default(), w!("STATIC"), w!("Startup test"),
                WS_POPUP, 196, 196, 800, 600, None, None, None, None,
            )?;
            let work = monitor_info(root).unwrap().rcWork;
            center_on_startup(root);
            let mut actual = RECT::default();
            let result = GetWindowRect(root, &mut actual);
            let visible = IsWindowVisible(root).as_bool();
            DestroyWindow(root)?;
            result?;
            assert!(!visible);
            assert_eq!(actual.right - actual.left, 800.min(work.right - work.left));
            assert_eq!(actual.bottom - actual.top, 600.min(work.bottom - work.top));
            assert!(((actual.left - work.left) - (work.right - actual.right)).abs() <= 1);
            assert!(((actual.top - work.top) - (work.bottom - actual.bottom)).abs() <= 1);
        }
        Ok(())
    }
    #[test]
    fn native_titlebar_hits_keep_controls_and_resize_edges_separate_at_each_dpi() -> Result<()> {
        struct Root(HWND);
        impl Drop for Root {
            fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.0); } }
        }
        unsafe {
            let root = Root(CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), w!("Drag test"),
                WS_POPUP, -1200, 100, 800, 600, None, None, None, None)?);
            let ui = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), w!("UI"),
                WS_CHILD, 0, 0, 800, 600, Some(root.0), None, None, None)?;
            let caption = Caption::new(root.0, ui)?;
            caption.set_drag_regions(&[Rect { x: 0., y: 4., width: 240., height: 32., ..Rect::default() }]);
            for scale in [1., 1.25, 1.5, 2.] {
                let before = caption.state.paint_count.get();
                SendMessageW(root.0, WM_SIZE, None, Some(LPARAM((600 << 16) | 800)));
                caption.refresh(scale)?;
                assert_eq!(caption.state.paint_count.get(), before + 1);
                let hit = |x: f64, y: f64| {
                    let mut point = POINT { x: (x * scale).round() as i32, y: (y * scale).round() as i32 };
                    let _ = ClientToScreen(caption.state.surface.get(), &mut point);
                    SendMessageW(caption.state.surface.get(), WM_NCHITTEST, None,
                        Some(LPARAM(((point.y as u16 as u32) << 16 | point.x as u16 as u32) as isize))).0
                };
                assert_eq!(hit(100., 20.), HTCAPTION as isize);
                let layer = caption.state.layer.borrow();
                let bitmap = layer.as_ref().unwrap();
                let pixel = *bitmap.bits.add((20. * scale).round() as usize * bitmap.size.cx as usize + (100. * scale).round() as usize);
                assert_eq!(pixel >> 24, 1, "drag pixels must receive layered-window mouse input");
                drop(layer);
                assert_eq!(hit(260., 20.), HTTRANSPARENT as isize, "toolbar keeps its input");
                assert_eq!(hit(100., 2.), HTTOP as isize, "surface owns the resize edge");
                assert_eq!(hit(100., 5.), HTTOP as isize, "resize wins over the 4px frame");
                assert_eq!(hit(100., 6.), HTCAPTION as isize, "drag starts after the resize edge");
                let region = Region::new(RECT::default())?;
                assert_ne!(GetWindowRgn(caption.state.surface.get(), region.0).0, 0);
                assert!(PtInRegion(region.0, (100. * scale) as i32, (20. * scale) as i32).as_bool());
                assert!(!PtInRegion(region.0, (260. * scale) as i32, (20. * scale) as i32).as_bool());
            }
            caption.set_drag_regions(&[]);
            caption.refresh(1.)?;
            assert!(!drag_owns_point(&caption.state, POINT { x: 100, y: 20 }));
        }
        Ok(())
    }
    #[test]
    fn caption_hover_crossfades_and_reverses_from_the_visible_level() {
        let now = Instant::now();
        let at = |ms| now + std::time::Duration::from_millis(ms);
        let mut motion = Motion::new(false, now);
        let close = Some(Button::Close);
        let max = Some(Button::Maximize);
        assert_eq!(motion.hover(close, true, now), ([0.; 3], true));
        let first = motion.hover(close, true, at(50)).0;
        assert!(first[2] > 0. && first[2] < 1.);
        assert_eq!(motion.hover(max, true, at(50)).0, first);
        let crossing = motion.hover(max, true, at(95)).0;
        assert!(crossing[2] > 0. && crossing[2] < first[2]);
        assert!(crossing[1] > 0. && crossing[1] < 1.);
        assert_eq!(motion.hover(close, true, at(95)).0, crossing);
        assert_eq!(motion.hover(close, true, at(250)), ([0., 0., 1.], false));
        assert!(motion.hover(None, true, at(250)).1);
        assert_eq!(motion.hover(None, true, at(410)), ([0.; 3], false));
        assert_eq!(motion.hover(max, false, at(411)), ([0., 1., 0.], false));
    }

    #[test]
    fn caption_hover_keeps_rounded_edges_and_transparent_hit_pixels() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let size = SIZE { cx: (40. * scale) as i32, cy: (44. * scale) as i32 };
            let rect = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
            let mut pixels = vec![INPUT_PIXEL; (size.cx * size.cy) as usize];
            paint_hover(&mut pixels, size, rect, scale, [196, 43, 28, 255], 1.);
            let read = |x: f64, y: f64| pixels[((y * scale) as i32 * size.cx + (x * scale) as i32) as usize];
            assert_eq!(read(2., 4.), INPUT_PIXEL);
            assert_eq!(read(20., 2.), INPUT_PIXEL);
            assert_eq!(read(20., 5.), 0xffc4_2b1c);
            assert_eq!(read(3., 22.), 0xffc4_2b1c);
            assert_eq!(read(39., 22.), INPUT_PIXEL);
            assert!(pixels.iter().all(|p| p >> 24 > 0));
            assert!(pixels.iter().any(|p| (2..255).contains(&(p >> 24))));
        }
    }

    #[test]
    fn caption_press_holds_releases_and_reverses_without_jumping() {
        let start = Instant::now();
        let at = |ms| start + std::time::Duration::from_millis(ms);
        for (i, button) in Button::ALL.into_iter().enumerate() {
            let mut motion = Motion::new(false, start);
            let (_, down, running) = motion.sample(false, Some(button), start);
            assert!(running && down[i] < 1.);
            let (_, held, running) = motion.sample(false, Some(button), at(60));
            assert_eq!(held[i], 0.72);
            assert_eq!(held[(i + 1) % 3], 1.);
            assert!(!running);
            let (_, up, running) = motion.sample(false, None, at(100));
            assert!(running);
            assert_eq!(up, held);
            let (_, releasing, _) = motion.sample(false, None, at(125));
            assert!(releasing[i] > held[i] && releasing[i] < 1.);
            assert_eq!(motion.sample(false, Some(button), at(125)).1, releasing);
            motion.sample(false, None, at(180));
            assert_eq!(motion.sample(false, None, at(400)), (0., [1.; 3], false));
        }
    }

    #[test]
    fn restore_outline_tracks_window_state_even_without_a_button_click() {
        let now = Instant::now();
        let mut motion = Motion::new(true, now);
        assert_eq!(motion.sample(true, None, now), (1., [1.; 3], false));
        assert_eq!(motion.sample(false, None, now).0, 1.);
        let midway = now + std::time::Duration::from_millis(50);
        let current = motion.sample(false, None, midway).0;
        assert!(current > 0. && current < 1.);
        assert_eq!(motion.sample(true, None, midway).0, current);
        assert_eq!(motion.sample(true, None, midway + std::time::Duration::from_millis(210)),
            (1., [1.; 3], false));
    }

    #[test]
    fn caption_glyphs_keep_rounded_strokes_at_fractional_dpi() {
        for scale in [1_f64, 1.25, 1.5, 1.75, 2.] {
            let side = (40. * scale).round() as i32;
            let size = SIZE { cx: side, cy: side };
            let rect = RECT { left: 0, top: 0, right: side, bottom: side };
            for button in Button::ALL {
                let mut pixels = vec![0; (side * side) as usize];
                paint_glyph(&mut pixels, size, rect, button, 0., scale, [255; 4]);
                assert!(pixels.iter().any(|p| (1..255).contains(&(p >> 24))));
                assert!(pixels.iter().eq(pixels.iter().rev()), "{button:?} at {scale}x");
                let mid = (side * side / 2 + side / 2) as usize;
                assert_eq!(pixels[mid] == 0, button == Button::Maximize);
            }
        }
        // The rear window's bottom edge must disappear under the front one.
        assert!(glyph_distance(Button::Maximize, 1., 0., 2.5) > 1.);
        assert_eq!(glyph_distance(Button::Maximize, 1., 0., -5.5), 0.);
    }
    #[test]
    fn shared_ink_colors_preserve_distinct_hover_glyph_and_input_alpha() {
        let palette = Palette {
            hover: [255, 255, 255, 13],
            foreground: [255, 255, 255, 168],
        };
        assert_eq!(blend(0, palette.hover, 1.), 0x0d0d_0d0d);
        assert_eq!(blend(0, palette.foreground, 1.), 0xa8a8_a8a8);
        assert_eq!(blend(0x0d0d_0d0d, palette.foreground, 1.), 0xacac_acac);
    }
    #[test]
    fn maximized_windows_drop_the_resize_strip() {
        assert_eq!(chrome_inset(false), RESIZE_BORDER);
        assert_eq!(chrome_inset(true), 0.);
    }
    #[test]
    #[allow(deprecated)]
    fn winit_custom_frame_supports_native_resize_and_survives_state_changes() {
        use winit::{
            dpi::PhysicalPosition,
            event_loop::EventLoop,
            platform::windows::EventLoopBuilderExtWindows,
            raw_window_handle::{HasWindowHandle, RawWindowHandle},
            window::{Window, WindowButtons},
        };

        let event_loop = EventLoop::builder().with_any_thread(true).build().unwrap();
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_decorations(false)
                    .with_visible(false)
                    .with_position(PhysicalPosition::new(-10000, -10000)),
            )
            .unwrap();
        let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
            panic!("expected a Windows HWND");
        };
        let root = HWND(handle.hwnd.get() as *mut _);
        unsafe {
            let ui = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("UI"),
                WS_CHILD,
                0,
                0,
                800,
                600,
                Some(root),
                None,
                None,
                None,
            )
            .unwrap();
            let caption = Caption::new(root, ui).unwrap();
            let assert_custom_frame = || {
                let style = GetWindowLongPtrW(root, GWL_STYLE) as u32;
                assert_eq!(style & WS_CAPTION.0, 0, "system caption must stay disabled");
                assert_ne!(style & WS_SYSMENU.0, 0, "keep the system window menu");
            };
            assert_custom_frame();
            // Exercise the real winit window procedure up to USER32's size command.
            window.set_visible(true);
            caption.refresh(1.).unwrap();
            caption.state.capture_commands.set(true);
            let surface = caption.state.surface.get();
            for (x, y, direction) in [(2, 300, WMSZ_LEFT), (791, 597, WMSZ_BOTTOMRIGHT)] {
                let mut point = POINT { x, y };
                assert!(ClientToScreen(surface, &mut point).as_bool());
                let coords =
                    LPARAM((((point.y as u16 as u32) << 16) | point.x as u16 as u32) as isize);
                let hit = SendMessageW(surface, WM_NCHITTEST, None, Some(coords)).0;
                assert!((HTSIZEFIRST..=HTSIZELAST).contains(&(hit as u32)));
                SendMessageW(surface, WM_NCLBUTTONDOWN, Some(WPARAM(hit as usize)), Some(coords));
                assert_eq!(caption.state.posted_command.get(), SC_SIZE | direction);
            }
            caption.state.capture_commands.set(false);
            for _ in 0..3 {
                // These APIs rebuild GWL_STYLE from winit's cached window flags.
                window.set_visible(true);
                window.set_title("Updated caption");
                assert_custom_frame();
                window.set_resizable(false);
                assert_custom_frame();
                window.set_resizable(true);
                window.set_enabled_buttons(WindowButtons::CLOSE | WindowButtons::MAXIMIZE);
                assert_custom_frame();
                window.set_enabled_buttons(WindowButtons::all());
                window.set_maximized(true);
                assert_custom_frame();
                let mut monitor = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                assert!(GetMonitorInfoW(
                    MonitorFromWindow(root, MONITOR_DEFAULTTONEAREST),
                    &mut monitor,
                )
                .as_bool());
                let mut outer = RECT::default();
                GetWindowRect(root, &mut outer).unwrap();
                assert_eq!(
                    outer, monitor.rcWork,
                    "maximized outer bounds must leave the taskbar uncovered"
                );
                window.set_maximized(false);
                assert_custom_frame();
                window.set_minimized(true);
                assert_custom_frame();
                window.set_minimized(false);
                window.set_visible(false);
                assert_custom_frame();
                let style = GetWindowLongPtrW(root, GWL_STYLE) as u32;
                for flag in [WS_THICKFRAME, WS_MINIMIZEBOX, WS_MAXIMIZEBOX] {
                    assert_ne!(style & flag.0, 0, "keep native resize/minimize/maximize");
                }
            }
        }
    }
    #[test]
    fn hit_region_excludes_adjacent_caption_controls() {
        let r = RECT {
            left: 1188,
            top: 0,
            right: 1234,
            bottom: 32,
        };
        assert!(contains(r, POINT { x: 1210, y: 12 }));
        assert!(!contains(r, POINT { x: 1234, y: 12 }));
        assert!(!contains(r, POINT { x: 1187, y: 12 }));
        assert_eq!(
            button_at(r, POINT { x: 1187, y: 12 }),
            Some(Button::Minimize)
        );
        assert_eq!(
            button_at(r, POINT { x: 1188, y: 12 }),
            Some(Button::Maximize)
        );
        assert_eq!(button_at(r, POINT { x: 1234, y: 12 }), Some(Button::Close));
        assert_eq!(button_at(r, POINT { x: 1280, y: 12 }), None);
        assert_eq!(button_at(r, POINT { x: 1210, y: 32 }), None);
    }
    #[test]
    fn surface_caption_clicks_minimize_maximize_and_close() {
        unsafe {
            let root = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Caption clicks"),
                WS_POPUP,
                -1600,
                80,
                800,
                600,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let ui = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("UI"),
                WS_CHILD,
                0,
                0,
                800,
                600,
                Some(root),
                None,
                None,
                None,
            )
            .unwrap();
            let caption = Caption::new(root, ui).unwrap();
            caption.state.capture_commands.set(true);
            caption
                .update(
                    Rect {
                        x: 36.,
                        y: 9.,
                        width: 28.,
                        height: 32.,
                        ..Rect::default()
                    },
                    800.,
                    true,
                    [212, 228, 251, 255],
                    [228, 239, 253, 255],
                    [40, 40, 40, 255],
                    1.,
                )
                .unwrap();
            SetWindowPos(ui, None, 0, 0, 640, 600, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
            caption.refresh(1.).unwrap();
            assert_eq!(caption.state.rect.get().left, 36);
            for button in Button::ALL {
                let rect = button.rect(caption.state.rect.get());
                let mut screen = POINT {
                    x: (rect.left + rect.right) / 2,
                    y: (rect.top + rect.bottom) / 2,
                };
                assert!(ClientToScreen(caption.state.surface.get(), &mut screen).as_bool());
                let coords =
                    LPARAM((((screen.y as u16 as u32) << 16) | screen.x as u16 as u32) as isize);
                assert_eq!(
                    SendMessageW(caption.state.surface.get(), WM_NCHITTEST, None, Some(coords)).0,
                    HTCLIENT as isize,
                    "{button:?} must stay on the caption surface"
                );
            }
            let click = |button: Button, inside: bool| {
                let rect = button.rect(caption.state.rect.get());
                let center = POINT {
                    x: (rect.left + rect.right) / 2,
                    y: (rect.top + rect.bottom) / 2,
                };
                let client =
                    LPARAM((((center.y as u16 as u32) << 16) | center.x as u16 as u32) as isize);
                SendMessageW(caption.state.surface.get(), WM_LBUTTONDOWN, None, Some(client));
                assert_eq!(caption.state.timer.get(), !caption.state.reduce_motion.get());
                let up = if inside { client } else { LPARAM(0) };
                SendMessageW(caption.state.surface.get(), WM_LBUTTONUP, None, Some(up));
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            };
            caption.state.posted_command.set(0);
            click(Button::Minimize, false);
            assert_eq!(caption.state.posted_command.get(), 0, "dragging off cancels minimize");
            click(Button::Minimize, true);
            assert_eq!(caption.state.posted_command.get(), SC_MINIMIZE);
            click(Button::Maximize, true);
            assert_eq!(caption.state.posted_command.get(), SC_MAXIMIZE);
            let style = GetWindowLongPtrW(root, GWL_STYLE);
            SetWindowLongPtrW(root, GWL_STYLE, style | WS_MAXIMIZE.0 as isize);
            assert!(IsZoomed(root).as_bool());
            click(Button::Maximize, true);
            assert_eq!(caption.state.posted_command.get(), SC_RESTORE);
            caption.set_motion_preferences(true, false);
            redraw_buttons(&caption.state);
            assert!(!caption.state.timer.get());
            assert_eq!(caption.state.motion.get().unwrap().restore.to, 1.);
            assert_eq!(caption.state.close_count.get(), 0);
            click(Button::Close, true);
            assert_eq!(caption.state.close_count.get(), 1);
            let _ = DestroyWindow(ui);
            let _ = DestroyWindow(root);
        }
    }
    #[test]
    fn real_hwnd_hit_testing_preserves_the_full_ui_background_at_each_dpi() {
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        unsafe {
            let root = TestWindow(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("Caption test"),
                    WS_POPUP,
                    -1500,
                    100,
                    800,
                    600,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let ui = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("UI"),
                WS_CHILD,
                0,
                0,
                800,
                600,
                Some(root.0),
                None,
                None,
                None,
            )
            .unwrap();
            let caption = Caption::new(root.0, ui).unwrap();
            caption.refresh(1.).unwrap();
            let initial_region = CreateRectRgn(0, 0, 0, 0);
            assert_eq!(GetWindowRgn(ui, initial_region).0, 0, "keep the gradient underneath the input surface");
            let _ = DeleteObject(initial_region.into());
            caption
                .update(
                    Rect {
                        x: 708.,
                        y: 0.,
                        width: 46.,
                        height: 32.,
                        ..Rect::default()
                    },
                    800.,
                    false,
                    [212, 228, 251, 255],
                    [228, 239, 253, 255],
                    [40, 40, 40, 255],
                    1.,
                )
                .unwrap();
            for scale in [1., 1.25, 1.5, 2.] {
                caption.refresh(scale).unwrap();
                let r = caption.state.rect.get();
                assert_eq!(r.right - r.left, (46. * scale).round() as i32);
                let mut point = POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                };
                let _ = ClientToScreen(root.0, &mut point);
                let coords =
                    LPARAM((((point.y as u16 as u32) << 16) | (point.x as u16 as u32)) as isize);
                assert_eq!(
                    SendMessageW(root.0, WM_NCHITTEST, None, Some(coords)).0,
                    HTMAXBUTTON as isize
                );
                let region = CreateRectRgn(0, 0, 0, 0);
                assert_eq!(GetWindowRgn(ui, region).0, 0);
                let _ = DeleteObject(region.into());
                // Real HWND routing must expose every edge/corner to USER32,
                // while all three caption controls share the native paint surface.
                let border = (RESIZE_BORDER * scale).round() as i32;
                let near = (3. * scale).round() as i32;
                let corner = (9. * scale).round() as i32;
                let cases = [
                    (near, 300, HTLEFT),
                    (800 - near, 300, HTRIGHT),
                    (400, near, HTTOP),
                    (400, 600 - near, HTBOTTOM),
                    (near, corner, HTTOPLEFT),
                    (800 - near, corner, HTTOPRIGHT),
                    (corner, 600 - near, HTBOTTOMLEFT),
                    (800 - corner, 600 - near, HTBOTTOMRIGHT),
                ];
                let ui_region = CreateRectRgn(0, 0, 0, 0);
                let surface_region = CreateRectRgn(0, 0, 0, 0);
                assert_eq!(GetWindowRgn(ui, ui_region).0, 0);
                assert_ne!(
                    GetWindowRgn(caption.state.surface.get(), surface_region).0,
                    0
                );
                for (x, y, hit) in cases {
                    let mut point = POINT { x, y };
                    let _ = ClientToScreen(root.0, &mut point);
                    let coords =
                        LPARAM((((point.y as u16 as u32) << 16) | point.x as u16 as u32) as isize);
                    assert_eq!(
                        SendMessageW(root.0, WM_NCHITTEST, None, Some(coords)).0,
                        hit as isize,
                        "scale={scale}, x={x}, y={y}"
                    );
                    assert!(PtInRegion(surface_region, x, y).as_bool());
                    let surface = caption.state.surface.get();
                    let actual = SendMessageW(surface, WM_NCHITTEST, None, Some(coords)).0;
                    assert_eq!(actual, hit as isize, "surface scale={scale}, x={x}, y={y}");
                }
                assert!(!PtInRegion(surface_region, border, 300).as_bool());
                for button in Button::ALL {
                    let rect = button.rect(r);
                    let (x, y) = ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
                    assert!(PtInRegion(surface_region, x, y).as_bool());
                    let mut point = POINT { x, y };
                    assert!(ClientToScreen(root.0, &mut point).as_bool());
                    let coords =
                        LPARAM((((point.y as u16 as u32) << 16) | point.x as u16 as u32) as isize);
                    assert_eq!(
                        SendMessageW(root.0, WM_NCHITTEST, None, Some(coords)).0,
                        button.hit() as isize
                    );
                }
                assert_hover_pixels(&caption, surface_region);
                for button in Button::ALL {
                    SendMessageW(
                        root.0,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(button.hit() as usize)),
                        None,
                    );
                    let rect = button.rect(r);
                    let (x, y) = ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
                    SendMessageW(
                        root.0,
                        WM_MOUSEMOVE,
                        None,
                        Some(LPARAM(((y << 16) | x) as isize)),
                    );
                    assert_eq!(caption.state.hot.get(), Some(button));
                    SendMessageW(root.0, WM_MOUSEMOVE, None, Some(LPARAM((100 << 16) | 400)));
                    assert_eq!(caption.state.hot.get(), None);
                    // Losing capture must cancel the pending system command.
                    SendMessageW(root.0, WM_CAPTURECHANGED, None, None);
                    assert_eq!(caption.state.pressed.get(), None);
                    let _ = ReleaseCapture();
                }
                let _ = DeleteObject(ui_region.into());
                let _ = DeleteObject(surface_region.into());
                assert_eq!(
                    SendMessageW(
                        caption.state.surface.get(),
                        WM_NCHITTEST,
                        None,
                        Some(coords)
                    )
                    .0,
                    HTCLIENT as isize,
                    "caption buttons stay on the surface so WebView2 cannot take the release"
                );
            }
            // Maximizing at the same dimensions must remove the resize inset;
            // restoring must install it again, even without a DOM report.
            let surface = caption.state.surface.get();
            let mut edge = POINT { x: 3, y: 300 };
            assert!(ClientToScreen(surface, &mut edge).as_bool());
            let coords = LPARAM((((edge.y as u16 as u32) << 16) | edge.x as u16 as u32) as isize);
            let edge_hit = || SendMessageW(surface, WM_NCHITTEST, None, Some(coords)).0;
            let style = GetWindowLongPtrW(root.0, GWL_STYLE);
            let _ = SetWindowLongPtrW(root.0, GWL_STYLE, style | WS_MAXIMIZE.0 as isize);
            assert!(IsZoomed(root.0).as_bool());
            caption.refresh(2.).unwrap();
            assert_eq!(edge_hit(), HTTRANSPARENT as isize);
            let region = CreateRectRgn(0, 0, 0, 0);
            assert_eq!(GetWindowRgn(ui, region).0, 0);
            let _ = SetWindowLongPtrW(root.0, GWL_STYLE, style);
            caption.refresh(2.).unwrap();
            assert_eq!(edge_hit(), HTLEFT as isize);
            caption.set_fullscreen(true);
            assert_eq!(edge_hit(), HTTRANSPARENT as isize);
            caption.set_fullscreen(false);
            caption.refresh(2.).unwrap();
            assert_eq!(edge_hit(), HTLEFT as isize);
            assert_eq!(GetWindowRgn(ui, region).0, 0);
            let _ = DeleteObject(region.into());
            assert_stable_hover(&caption);
            assert_translucent_pixels(&caption);
        }
    }

    unsafe fn assert_stable_hover(caption: &Caption) {
        let counter = &caption.state.paint_count;
        for button in Button::ALL {
            SendMessageW(
                caption.root,
                WM_NCMOUSEMOVE,
                Some(WPARAM(button.hit() as usize)),
                None,
            );
            let paints = counter.get();
            assert!(paints > 0);
            for _ in 0..100 {
                SendMessageW(
                    caption.root,
                    WM_NCMOUSEMOVE,
                    Some(WPARAM(button.hit() as usize)),
                    None,
                );
            }
            assert_eq!(
                counter.get(),
                paints,
                "stationary hover must not force repaint: {button:?}"
            );
            // Leaving repaints once to clear hover, then stays idle as well.
            SendMessageW(caption.root, WM_NCMOUSELEAVE, None, None);
            assert!(counter.get() > paints);
            let paints = counter.get();
            SendMessageW(caption.root, WM_NCMOUSELEAVE, None, None);
            assert_eq!(counter.get(), paints);
        }
    }

    unsafe fn assert_translucent_pixels(caption: &Caption) {
        let s = &caption.state;
        caption.set_motion_preferences(true, false);
        for (alpha, expected) in [(64, 0x4032190a), (128, 0x80643214), (255, 0xffc86428)] {
            s.palette.set(Palette {
                hover: [200, 100, 40, alpha],
                foreground: [40, 40, 40, 255],
            });
            caption.refresh(2.).unwrap();
            let read = |x: i32, y: i32| {
                let layer = s.layer.borrow();
                let bitmap = layer.as_ref().unwrap();
                *bitmap.bits.add((y * bitmap.size.cx + x) as usize)
            };
            let r = Button::Maximize.rect(s.rect.get());
            assert_eq!(read((r.left + r.right) / 2, 1), 0x0100_0000);
            assert_eq!(read(1, 100), 0x0100_0000);
            // Changing hover reuses the backing bitmap and preserves per-pixel
            // alpha, while the close affordance stays fully opaque red.
            let bits = s.layer.borrow().as_ref().unwrap().bits;
            set_hot(s, Some(Button::Maximize));
            assert_eq!(read((r.left + r.right) / 2, r.top + 12), expected);
            assert_eq!(s.layer.borrow().as_ref().unwrap().bits, bits);
            set_hot(s, Some(Button::Close));
            let close = Button::Close.rect(s.rect.get());
            assert_eq!(read(close.right - 1, 1), INPUT_PIXEL);
            assert_eq!(read((close.left + close.right) / 2, close.top + 12), 0xffc42b1c);
            set_hot(s, None);
        }
        // A white glass tint must not thin the close button's white glyph.
        s.palette.set(Palette {
            hover: [255, 255, 255, 128],
            foreground: [40, 40, 40, 255],
        });
        set_hot(s, Some(Button::Close));
        let close = Button::Close.rect(s.rect.get());
        let side = (7.5 * s.scale.get()).round() as i32;
        let x = (close.left + close.right - side) / 2;
        let y = (close.top + close.bottom - side) / 2;
        {
            let layer = s.layer.borrow();
            let bitmap = layer.as_ref().unwrap();
            assert_eq!(
                *bitmap.bits.add((y * bitmap.size.cx + x) as usize),
                0xffff_ffff
            );
        }
        set_hot(s, None);
        // The old caption fades completely before the hit targets switch sides.
        let bounds = s.rect.get();
        let visible_ink = || {
            let layer = s.layer.borrow();
            let bitmap = layer.as_ref().unwrap();
            let mut count = 0;
            for y in bounds.top..bounds.bottom {
                for x in bounds.left..bounds.right {
                    if *bitmap.bits.add((y * bitmap.size.cx + x) as usize) != INPUT_PIXEL {
                        count += 1;
                    }
                }
            }
            count
        };
        let full = visible_ink();
        caption.set_presentation(CaptionPresentation { scale: 0.55, opacity: 0.5 });
        caption.refresh(2.).unwrap();
        assert!((1..full).contains(&visible_ink()));
        caption.set_presentation(CaptionPresentation { scale: 0.45, opacity: 0. });
        caption.refresh(2.).unwrap();
        assert_eq!(visible_ink(), 0);
        assert_eq!(s.rect.get(), bounds);
        caption.set_presentation(CaptionPresentation::default());
        caption.refresh(2.).unwrap();
        assert_eq!(visible_ink(), full);
        // A sliding Library hands the buttons to the WebView. Even a native
        // resize during the slide must not bring the old hit targets back.
        let anchor = s.anchor.get();
        let center = POINT { x: (bounds.left + bounds.right) / 2, y: (bounds.top + bounds.bottom) / 2 };
        assert_eq!(surface_button(s, center), Some(Button::Maximize));
        caption.suspend_controls(2.).unwrap();
        caption.refresh(2.).unwrap();
        assert_eq!(visible_ink(), 0);
        assert_eq!(surface_button(s, center), None);
        assert!(s.drag_regions.borrow().is_empty());
        s.anchor.set(anchor);
        caption.refresh(2.).unwrap();
        assert_eq!(visible_ink(), full);
        assert_eq!(surface_button(s, center), Some(Button::Maximize));
        // The owned surface follows moves without relying on a DOM resize.
        SetWindowPos(
            caption.root,
            None,
            -1200,
            120,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        )
        .unwrap();
        let _ = ShowWindow(caption.root, SW_SHOWNOACTIVATE);
        let mut root = RECT::default();
        let mut surface = RECT::default();
        GetWindowRect(caption.root, &mut root).unwrap();
        GetWindowRect(s.surface.get(), &mut surface).unwrap();
        assert_eq!(surface, root);
        assert!(IsWindowVisible(s.surface.get()).as_bool());
        let _ = ShowWindow(caption.root, SW_HIDE);
        assert!(!IsWindowVisible(s.surface.get()).as_bool());
    }

    // Render through the actual native surface's region, including the top and
    // right resize strips. Its input pixels must preserve the WebView below.
    unsafe fn assert_hover_pixels(caption: &Caption, region: HRGN) {
        let s = &caption.state;
        caption.set_motion_preferences(false, true);
        for hot in Button::ALL.into_iter().map(Some).chain([None]) {
            if let Some(button) = hot {
                SendMessageW(
                    caption.root,
                    WM_NCMOUSEMOVE,
                    Some(WPARAM(button.hit() as usize)),
                    None,
                );
            } else {
                SendMessageW(caption.root, WM_NCMOUSELEAVE, None, None);
            }
            let layer = s.layer.borrow();
            let bitmap = layer.as_ref().unwrap();
            let read = |x: i32, y: i32| {
                assert!(PtInRegion(region, x, y).as_bool());
                *bitmap.bits.add((y * bitmap.size.cx + x) as usize)
            };
            for button in Button::ALL {
                let r = button.rect(s.rect.get());
                let expected = match (hot == Some(button), button) {
                    (true, Button::Close) => 0xffc4_2b1c,
                    (true, _) => blend(0, s.palette.get().hover, 1.),
                    _ => INPUT_PIXEL,
                };
                let x = (r.left + r.right) / 2;
                assert_eq!(read(x, 1), INPUT_PIXEL, "top strip: {button:?}, hot={hot:?}");
                assert_eq!(read(x, r.top + (6. * s.scale.get()) as i32), expected);
                if button == Button::Close {
                    assert_eq!(read(r.right - 1, (r.top + r.bottom) / 2), INPUT_PIXEL, "right strip, hot={hot:?}");
                }
            }
        }
        caption.set_motion_preferences(false, false);
    }
}
