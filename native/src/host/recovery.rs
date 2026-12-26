//! Recovery for browsing WebViews. The shell, popup UI and agent use separate
//! environments and must stay alive while the browsing process restarts.
use super::{App, Event, EventLoopProxy, WebView, WebViewExtWindows};
use crate::downloads::DownloadState;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{
    take_pwstr,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_DOWNLOAD_PROCESS_CRASHED,
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
    },
    ProcessFailedEventHandler, WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{w, PWSTR};

const RETRY_INTERVAL: Duration = Duration::from_secs(30);
const RELOAD_MESSAGE: &str = "网页进程意外退出，请重新加载。";

#[derive(Default)]
struct Retry(Cell<Option<Instant>>);

impl Retry {
    fn allow(&self, now: Instant) -> bool {
        if self
            .0
            .get()
            .is_some_and(|last| now.duration_since(last) < RETRY_INTERVAL)
        {
            return false;
        }
        self.0.set(Some(now));
        true
    }
}

// WebView2's Reload can silently resubmit the last POST. Only use it when
// we've observed one unambiguous GET for the committed document.
#[derive(Default)]
enum DocumentRequest {
    #[default]
    Unknown,
    Started,
    Get(String),
}

#[derive(Default)]
pub(super) struct Renderer {
    retry: Retry,
    pending: Cell<DocumentRequest>,
    can_reload: Cell<bool>,
}

impl Renderer {
    pub(super) fn watch(self: &Rc<Self>, view: &WebView) -> windows::core::Result<()> {
        let state = self.clone();
        let request = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            state.requested(|| unsafe {
                let request = args?.Request().ok()?;
                let mut method = PWSTR::null();
                request.Method(&mut method).ok()?;
                if take_pwstr(method) != "GET" {
                    return None;
                }
                let mut uri = PWSTR::null();
                request.Uri(&mut uri).ok()?;
                Some(take_pwstr(uri))
            });
            Ok(())
        }));
        unsafe {
            let core = view.webview();
            core.add_WebResourceRequested(&request, &mut 0)?;
            core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT)
        }
    }

    pub(super) fn starting(&self) {
        self.pending.set(DocumentRequest::Started);
        self.can_reload.set(false);
    }

    fn requested(&self, get_url: impl FnOnce() -> Option<String>) {
        // The document filter can include iframes. A second request before
        // ContentLoading makes attribution ambiguous. Ignore later subframes.
        if matches!(self.pending.take(), DocumentRequest::Started) {
            if let Some(url) = get_url() {
                self.pending.set(DocumentRequest::Get(url));
            }
        }
    }

    pub(super) fn committed(&self, url: &str) {
        self.can_reload.set(matches!(self.pending.take(),
            DocumentRequest::Get(get) if get.split('#').next() == url.split('#').next()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ViewFailure {
    Closed,
    RendererExited,
}

#[derive(Default)]
struct Pending {
    browser_exited: Cell<bool>,
    closed: RefCell<Vec<isize>>,
    renderers: RefCell<Vec<isize>>,
}

impl Pending {
    fn push(&self, hwnd: isize, failure: ViewFailure) -> bool {
        if self.browser_exited.get() {
            return false;
        }
        let mut views = match failure {
            ViewFailure::Closed => self.closed.borrow_mut(),
            ViewFailure::RendererExited => self.renderers.borrow_mut(),
        };
        views.push(hwnd);
        views.len() == 1
    }

    fn process_failed(&self, hwnd: isize, kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> bool {
        match kind {
            // ProcessFailed fires once per controller for a single browser failure.
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                !self.browser_exited.replace(true)
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                self.push(hwnd, ViewFailure::RendererExited)
            }
            // A transient hang, subframe or GPU failure must not reload the page.
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Recovery {
    pending: Rc<Pending>,
    restart_pending: bool,
    retry: Retry,
}

impl Recovery {
    pub(super) fn watch(
        &self,
        view: &WebView,
        proxy: EventLoopProxy<Event>,
    ) -> windows::core::Result<()> {
        let hwnd = view.hwnd().0 as isize;
        // Wry destroys the window on WindowCloseRequested, even for ordinary
        // tabs and temporary previews. Only enqueue work inside COM callbacks.
        let pending = self.pending.clone();
        let wake = proxy.clone();
        let close = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            if pending.push(hwnd, ViewFailure::Closed) {
                let _ = wake.send_event(Event::RecoverWebViews);
            }
            Ok(())
        }));
        let pending = self.pending.clone();
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = Default::default();
            unsafe {
                args.ProcessFailedKind(&mut kind)?;
            }
            if pending.process_failed(hwnd, kind) {
                let _ = proxy.send_event(Event::RecoverWebViews);
            }
            Ok(())
        }));
        unsafe {
            let core = view.webview();
            core.add_WindowCloseRequested(&close, &mut 0)?;
            core.add_ProcessFailed(&handler, &mut 0)
        }
    }
}

impl App {
    fn remove_failed_preview(&mut self, id: &str) {
        self.preview_captures.cancel(id);
        self.preview_renders.remove(id);
        if self.thumbnails.image(id).is_none() {
            self.emit(json!({"type":"tabPreviewUnavailable","id":id}));
        }
    }

    fn discard_failed_views(&mut self) {
        // Every old controller is now closed. In particular, release resize
        // handles before dropping their pages and don't animate a dead HWND.
        self.split_exit = None;
        self.split_entry_pending = false;
        self.presented_split = None;
        if let Some(handle) = &self.split_handle {
            handle.cancel();
            handle.take_update();
            let _ = handle.configure(None);
        }
        if let Some(handle) = &self.sidebar_handle {
            handle.cancel();
            handle.take_update();
            let _ = handle.configure(None);
        }
        if let Err(error) = self.restore_page_window(false) {
            eprintln!("Rove restore window: {error}");
        }
        self.close_find(true);
        self.close_page_menu();
        self.page_menu_inbox.take();
        self.page_menu_focus = None;
        self.page_save.take();
        self.page_screenshot.take();
        self.close_extension_menu();
        self.stop_read_aloud();
        self.permissions.inbox.take();
        self.permissions.waiting.clear();
        self.external_app = None;
        drop(self.web_popup_inbox.take());
        self.tab_captures.clear();
        self.clear_preview_renders();
        if self.tab_preview.take().is_some() {
            self.emit(json!({"type":"tabPreviewDismissed"}));
        }

        self.reader.take();
        self.reader_epoch += 1;
        self.reader_request = None;
        self.reader_available.clear();
        self.publish_reader();
        self.pages.clear();
        self.stop_codex_share();
        self.sleep_queue.clear();
        self.publish_sleep_state();
        for id in std::mem::take(&mut self.playing) {
            self.emit(json!({"type":"audio", "id":id, "playing":false}));
        }
        for tab in &mut self.state.tabs {
            tab.loading = false;
        }
        self.publish();
    }

    fn interrupt_web_operations(&mut self) {
        // Downloads can no longer deliver a terminal callback. Release their
        // COM objects outside the RefCell borrow, as in refresh_downloads.
        let operations = self.download_ops.take();
        if !operations.is_empty() {
            for id in operations.keys() {
                let mut downloads = self.downloads.borrow_mut();
                if downloads.get(id).is_some_and(|item| item.is_active()) {
                    let reason = crate::downloads::interrupt_reason_text(
                        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_DOWNLOAD_PROCESS_CRASHED,
                    );
                    downloads.finish(id, DownloadState::Failed, Some(reason));
                }
            }
            drop(operations);
            self.save_downloads();
            self.publish_downloads(false);
        }
        if let Some((kind, _)) = self.data_clear.as_mut().and_then(|clear| clear.view.take()) {
            self.report_data_clear(kind, false);
            self.clear_next_browsing_data();
        }
    }

    pub(super) fn recover_webviews(&mut self) {
        // Layout, resize or navigation can already be queued ahead of the
        // wake-up event. Handle the failure before they touch dead controllers.
        if self.web_recovery.pending.browser_exited.get() {
            // Old callbacks retain their own pending state and cannot invalidate
            // new controllers during a nested message pump.
            self.web_recovery.pending = Rc::default();
            self.discard_failed_views();
            self.interrupt_web_operations();
            self.web_recovery.restart_pending = true;
            if self.quit_pending && self.peek.take().is_some() {
                self.peek_visible.set(false);
                self.publish_peek();
            }
        }
        for hwnd in self.web_recovery.pending.closed.take() {
            self.recover_view(hwnd, ViewFailure::Closed);
        }
        // Drop invalid controllers immediately, but don't start new navigations
        // behind a quit prompt. Canceling the prompt drains the remaining work.
        if self.quit_pending {
            return;
        }
        if std::mem::take(&mut self.web_recovery.restart_pending) {
            self.restore_browser();
        }
        for hwnd in self.web_recovery.pending.renderers.take() {
            self.recover_view(hwnd, ViewFailure::RendererExited);
        }
    }

    fn restore_browser(&mut self) {
        // Reuse the profile and its original startup options. sync builds only
        // the active tab and its split partner. Hidden tabs remain lazy.
        let restart = self.web_recovery.retry.allow(Instant::now());
        if let Some(mut peek) = self.peek.take() {
            if restart && peek.phase != super::PeekPhase::Closing {
                match self.build_page(&peek.tab) {
                    Ok(page) => {
                        peek.page = page;
                        peek.surface = None;
                        peek.opening_capture = false;
                        peek.shown.set(false);
                        self.peek = Some(peek);
                    }
                    Err(error) => eprintln!("Rove restore Peek: {error}"),
                }
            }
            self.peek_visible.set(self.peek.is_some());
            self.publish_peek();
        }
        if restart {
            if let Err(error) = self.sync() {
                eprintln!("Rove restore pages: {error}");
                self.error(RELOAD_MESSAGE);
            }
        } else {
            self.error(RELOAD_MESSAGE);
        }
    }

    fn recover_view(&mut self, hwnd: isize, failure: ViewFailure) {
        if self.web_recovery.pending.browser_exited.get() {
            return;
        }
        if let Some(id) = self
            .preview_renders
            .iter()
            .find_map(|(id, render)| (render.view.hwnd().0 as isize == hwnd).then(|| id.clone()))
        {
            self.remove_failed_preview(&id);
            return;
        }
        if self
            .extension_view
            .as_ref()
            .is_some_and(|ext| ext.view.hwnd().0 as isize == hwnd)
        {
            self.close_extension_menu();
            return;
        }
        if let Some(reader) = &self.reader {
            if self
                .pages
                .get(&reader.id)
                .is_some_and(|page| page.view.hwnd().0 as isize == hwnd)
            {
                self.close_reader();
                return;
            }
            if reader.original.view.hwnd().0 as isize == hwnd {
                if failure == ViewFailure::Closed {
                    let id = reader.id.clone();
                    self.page_closed(&id);
                    return;
                }
                self.close_reader();
            }
        }
        let Some((id, page)) = self
            .pages
            .iter()
            .chain(self.peek.iter().map(|peek| (&peek.tab.id, &peek.page)))
            .find(|(_, page)| page.view.hwnd().0 as isize == hwnd)
        else {
            return;
        };
        if failure == ViewFailure::Closed {
            let id = id.clone();
            self.page_closed(&id);
            return;
        }
        if page.renderer.retry.allow(Instant::now()) {
            let result = if page.renderer.can_reload.get() {
                page.view.reload()
            } else {
                page.view.load_url(&page.url)
            };
            match result {
                Ok(()) => return,
                Err(error) => eprintln!("Rove renderer reload: {error}"),
            }
        }
        // A renderer killed mid-load may never send NavigationCompleted.
        // Stop the spinner before offering the user an explicit reload.
        let (id, visible) = (id.clone(), page.visible.get());
        if let Some(peek) = self.peek.as_mut().filter(|peek| peek.tab.id == id) {
            peek.tab.loading = false;
            self.publish_peek();
        } else if let Some(tab) = self
            .state
            .tabs
            .iter_mut()
            .find(|tab| tab.id == id && tab.loading)
        {
            tab.loading = false;
            self.publish();
        }
        if visible {
            self.error(RELOAD_MESSAGE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    };

    #[test]
    fn only_main_renderer_and_browser_exits_need_recovery() {
        let pending = Pending::default();
        for kind in [
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
        ] {
            assert!(!pending.process_failed(1, kind));
        }
        let renderer = COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
        let browser = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
        assert!(pending.process_failed(3, renderer));
        assert!(pending.push(2, ViewFailure::Closed));
        assert_eq!(pending.closed.take(), [2]);
        assert_eq!(pending.renderers.take(), [3]);
        assert!(pending.process_failed(4, browser));
        assert!(pending.browser_exited.get());
        assert!(!pending.process_failed(5, browser));
        assert!(!pending.process_failed(3, renderer));
        assert!(!pending.push(2, ViewFailure::Closed));
    }

    #[test]
    fn reload_requires_an_unambiguous_get_for_the_current_document() {
        let renderer = Renderer::default();
        let url = "https://example.test/entry";
        renderer.starting();
        renderer.requested(|| Some(url.into()));
        renderer.committed(&format!("{url}#section"));
        renderer.requested(|| panic!("a later iframe should not be inspected"));
        assert!(renderer.can_reload.get());

        renderer.starting();
        assert!(!renderer.can_reload.get());
        renderer.requested(|| None); // POST
        renderer.requested(|| Some(url.into()));
        renderer.committed(url);
        assert!(!renderer.can_reload.get());

        renderer.starting();
        renderer.requested(|| Some(url.into()));
        renderer.requested(|| None);
        renderer.committed(url);
        assert!(!renderer.can_reload.get());

        renderer.starting();
        renderer.requested(|| Some(url.into()));
        renderer.starting(); // redirect
        renderer.committed(url);
        assert!(!renderer.can_reload.get());

        renderer.starting();
        renderer.requested(|| Some(url.into()));
        renderer.committed("https://example.test/another");
        assert!(!renderer.can_reload.get());
    }

    #[test]
    fn automatic_reload_is_bounded_per_controller() {
        let now = Instant::now();
        let retry = Retry::default();
        assert!(retry.allow(now));
        assert!(!retry.allow(now + Duration::from_secs(1)));
        assert!(Retry::default().allow(now));
        assert!(retry.allow(now + RETRY_INTERVAL));
    }
}
