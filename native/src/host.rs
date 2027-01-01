use crate::update_task::UpdateTask;
use crate::{
    agent_bridge::{self, BrowserCommand},
    chrome_store,
    clip::WindowClip,
    codex_access::SiteAccess,
    downloads::{DownloadItem, DownloadState, Downloads},
    extensions,
    model::{self, Command, PeekPhase, Point, Rect, State, Tab, TabSwitcherInput},
    permissions,
    storage::{Storage, WindowSize},
    web_settings::{self, BrowsingDataKind},
};
use include_dir::{include_dir, Dir};
use serde_json::json;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::{Path as FilePath, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, BytesReceivedChangedEventHandler, DOMContentLoadedEventHandler,
    ContainsFullScreenElementChangedEventHandler, ContentLoadingEventHandler, DownloadStartingEventHandler, LaunchingExternalUriSchemeEventHandler, FaviconChangedEventHandler,
    FocusChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler, StateChangedEventHandler,
    TrySuspendCompletedHandler, ZoomFactorChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2DownloadOperation, ICoreWebView2Environment,
        ICoreWebView2NavigationStartingEventArgs3,
        ICoreWebView2Deferral, ICoreWebView2NewWindowRequestedEventArgs,
        ICoreWebView2NewWindowRequestedEventArgs2, ICoreWebView2NewWindowRequestedEventArgs3,
        ICoreWebView2_15, ICoreWebView2_18, ICoreWebView2_2, ICoreWebView2_3,
        ICoreWebView2_4, ICoreWebView2_9,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED,
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED,
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
        COREWEBVIEW2_NAVIGATION_KIND_BACK_OR_FORWARD, COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT,
    },
    NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    SourceChangedEventHandler,
};
use windows::{
    core::{Interface, BOOL, PWSTR, HSTRING},
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::ScreenToClient,
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_LWIN, VK_RWIN, VK_MENU, VK_SHIFT},
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos,
                GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, IsChild, IsWindowVisible, SetWindowPos,
                GUITHREADINFO, HWND_BOTTOM, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_NOZORDER, SWP_HIDEWINDOW, SWP_SHOWWINDOW, SW_SHOWNORMAL,
            },
        },
    },
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::windows::WindowAttributesExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Fullscreen, Icon, Window, WindowId},
};
use wry::{
    PageLoadEvent, ScrollBarStyle, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};

mod recovery;
mod startup;

static ASSETS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../dist");
const AGENT_TAB_PAGE_SIZE: usize = 8;

struct BrowsingDataClear {
    request_id: Option<String>,
    pending: VecDeque<BrowsingDataKind>,
    view: Option<(BrowsingDataKind, WebView)>,
}

enum HistoryAction {
    Back,
    Forward,
    Reload,
}

impl HistoryAction {
    fn available(&self, page: &WebView) -> wry::Result<bool> {
        match self {
            Self::Back => page.can_go_back(),
            Self::Forward => page.can_go_forward(),
            Self::Reload => Ok(true),
        }
    }

    fn navigate(self, page: &Page) -> wry::Result<()> {
        match self {
            Self::Back => page.view.go_back(),
            Self::Forward => page.view.go_forward(),
            Self::Reload => page.reload(),
        }
    }
}

// Match theme.css --surface, including the empty frame before a document paints.
fn app_icon() -> Result<Icon, Box<dyn std::error::Error>> {
    let image = image::load_from_memory(include_bytes!("../assets/icon.png"))?.into_rgba8();
    let (width, height) = image.dimensions();
    Ok(Icon::from_rgba(image.into_raw(), width, height)?)
}
pub(crate) fn surface_color(dark: bool) -> wry::RGBA {
    if dark {
        (30, 30, 32, 255)
    } else {
        (255, 255, 255, 255)
    }
}
fn browser_args(ui: bool, devtools_mcp: bool, smooth_scrolling: bool) -> String {
    let mut args = if ui {
        String::from("--autoplay-policy=user-gesture-required")
    } else {
        // Embedded camera previews may start after the permission prompt,
        // when the requesting frame no longer has a transient user gesture.
        String::from("--autoplay-policy=document-user-activation-required")
    };
    args.push_str(if smooth_scrolling {
        " --enable-smooth-scrolling"
    } else {
        " --disable-smooth-scrolling"
    });
    // WebView2 writes the chosen port and browser endpoint to DevToolsActivePort.
    // Expose only the browsing environment through the MCP integration.
    let port = (!ui && devtools_mcp).then_some(0u16);
    // The fixed ports used by native smoke tests remain debug-build only.
    #[cfg(debug_assertions)]
    let port = port.or_else(|| {
        std::env::var("ERA_DEBUG_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|p| *p >= 1024 && *p < 65535)
            .map(|p| if ui { p } else { p + 1 })
    });
    if let Some(port) = port {
        args.push_str(&format!(
            " --remote-debugging-address=127.0.0.1 --remote-debugging-port={port}"
        ));
    }
    args
}
fn browsing_webview(
    context: &mut WebContext,
    environment: Option<ICoreWebView2Environment>,
    args: String,
    font_fingerprint_protection: bool,
) -> WebViewBuilder<'_> {
    let builder = web_settings::browsing_builder(
        context,
        args,
        font_fingerprint_protection,
    )
    .with_scroll_bar_style(ScrollBarStyle::FluentOverlay)
    .with_incognito(crate::inprivate::enabled())
    .with_browser_extensions_enabled(!crate::inprivate::enabled());
    if let Some(environment) = environment {
        builder.with_environment(environment)
    } else {
        builder
    }
}
#[derive(Debug)]
enum PageLoad {
    Started,
    Content(String),
    Finished(String),
}

#[derive(Debug)]
enum Event {
    TouchpadContact(bool),
    Agent(crate::agent_bridge::Request),
    Codex(crate::agent_bridge::Request),
    CodexScreenshot {
        id: String,
        url: String,
        scope: uuid::Uuid,
        generation: u64,
        deadline: Instant,
        reply: std::sync::mpsc::SyncSender<agent_bridge::Response>,
        image: Option<String>,
    },
    ExternalUrls(Vec<String>),
    ImportSources(Vec<crate::import::Source>),
    ImportRead(Vec<crate::import::Batch>),
    ExtensionPreparationStarted(uuid::Uuid, &'static [extensions::Step], Option<extensions::Preview>),
    ExtensionProgress(uuid::Uuid, extensions::Step, Option<u8>),
    ExtensionPrepared(uuid::Uuid, Result<extensions::Prepared, String>),
    ExtensionBackground(uuid::Uuid, Rect, String),
    ExtensionView(uuid::Uuid, crate::extension_view::Event),
    PageMenuRequested,
    ContextMenuBackdrop(u64, usize, Rect, String),
    RestoreKeyboardFocus,
    WorkspaceHintInput,
    Layout,
    SplitResize,
    SidebarResize,
    SplitExited(u64),
    DataCleared(BrowsingDataKind, isize, bool),
    HistoryCleared(bool),
    HistorySearch(
        crate::history_search::Request,
        rusqlite::Result<Vec<crate::storage::Entry>>,
    ),
    HistoryPage(String, rusqlite::Result<crate::history::Page>),
    HistoryEdited(String, rusqlite::Result<(bool, bool)>),
    Command(Command),
    RecoverWebViews,
    Title(String, isize, String),
    Load(String, isize, PageLoad),
    HistoryChanged(String, isize),
    Source(String, isize, String, bool),
    PageFullscreen(String, isize, bool),
    Favicon(String, String, String),
    /// Icon links the loaded page declares, for the sharper fetch that follows.
    FaviconLinks(String, String, Vec<crate::favicon::Link>),
    /// The fetched icon of a page's site; `None` when the site had none.
    SiteIcon(String, String, Option<String>),
    /// Site icons fetched for saved addresses: the one-time legacy icon upgrade.
    IconsRefreshed(Vec<(String, Option<String>)>),
    Shortcut(String, bool, isize),
    Open(String, String),
    WebPopupRequested,
    OpenApp(crate::external_uri::Request),
    PeekRequest(String, String, Option<Point>),
    PeekSurface(String, u64, Option<String>),
    Suggestions(u64, Vec<String>),
    Thumbnail { id: String, url: String, version: u64, ticket: u64, image: Option<String> },
    PreviewNavigation(String, u64, crate::preview::Navigation),
    PreviewThumbnail {
        id: String,
        epoch: u64,
        ticket: u64,
        fully_loaded: bool,
        image: Option<String>,
    },
    FindMatches(u64, Option<model::FindPane>, i32, i32),
    ChoosePageSavePath,
    PageSaveFinished(Result<bool, String>),
    PageScreenshotReady(uuid::Uuid, Result<crate::capture::Screenshot, String>),
    ReaderAvailable(String, String, bool),
    ReaderArticle(String, String, u64, Option<crate::reader::Article>),
    ReaderLink(String, String),
    ReaderDeadline(u64),
    ReaderReady(u64),
    ReaderMotionDone(u64, bool),
    ReaderMotionFailed(u64),
    ReaderResources(u64, u8),
    ReadAloudText(u64, Option<crate::read_aloud::Text>),
    /// A page's controller reported a new zoom factor.
    Zoom(String, isize, f64),
    /// A page started or stopped playing sound.
    Audio(String, isize, bool),
    MediaControlFinished(String, u64, crate::site::MediaOutcome),
    NowPlayingDetails(String, u64, Option<crate::site::NowPlayingDetails>),
    /// The download list changed; persist only for starts and state changes,
    /// not for every bytes tick.
    DownloadsChanged {
        persist: bool,
    },
    /// A new download joined the list and needs its initial state published.
    DownloadStarted,
    DownloadFilesChecked(Vec<(String, String, bool)>),
    DownloadThumbnails(Vec<(String, String)>),
    /// Zigzag `TabSleep`: every tick, background pages nobody has seen for a
    /// while give their memory back.
    SleepTick,
    /// A background page's `TrySuspend` finished; `true` when it slept.
    SleepDone(String, isize, bool),
    StorageWriteError(String),
    PermissionsChanged,
    UpdateChecked(UpdateTask, Result<crate::updates::Offer, crate::updates::Report>),
    DownloadProgress(UpdateTask, crate::updates::Report),
    UpdateProgress(crate::updates::Report),
    UpdateDownloaded(UpdateTask, Result<crate::updates::DownloadedUpdate, crate::updates::Report>),
    UpdatePrepared(Result<(crate::update_install::PreparedUpdate, crate::updates::Report), crate::updates::Report>),
}
struct Page {
    permission_document: Rc<permissions::Document>,
    agent_frames: Rc<crate::agent_frames::Frames>,
    media: Rc<crate::site::MediaPlayback>,
    view: WebView,
    save_path: crate::page_output::SavePath,
    resize_surface: Rc<crate::resize_surface::Surface>,
    url: String,
    clip: Rc<WindowClip>,
    thumbnail_version: u64,
    thumbnail_attempt: Option<u64>,
    visible: Cell<bool>,
    bounds: Rc<Cell<Option<[i32; 4]>>>,
    viewport: Rc<Cell<Option<[i32; 2]>>>,
    dark: Cell<bool>,
    transparent: bool,
    zoom_default: Cell<f64>,
    navigation: Rc<NavigationPolicy>,
    error_page: Rc<crate::error_page::ErrorPage>,
    renderer: Rc<recovery::Renderer>,
    /// The page is suspended (`ICoreWebView2_3::TrySuspend`). Runtime only.
    sleeping: Rc<Cell<bool>>,
    /// A suspension is in flight; do not ask for another.
    sleep_pending: Rc<Cell<bool>>,
    /// A suspension that failed is not retried for `sleep::RETRY_AFTER`.
    sleep_failed_at: Cell<Option<Instant>>,
}
struct NavigationPolicy {
    external_document: crate::external_uri::Document,
    bookmarked: Cell<bool>,
    current: RefCell<String>,
    host_navigation: Cell<bool>,
}
/// WebView2 event args stay on the UI thread. Only a wake signal enters the event loop.
struct WebPopupRequest {
    source: String,
    url: String,
    navigation: std::rc::Weak<NavigationPolicy>,
    generation: u64,
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}
impl Drop for WebPopupRequest {
    fn drop(&mut self) { let _ = unsafe { self.deferral.Complete() }; }
}
type WebPopupInbox = Rc<RefCell<VecDeque<WebPopupRequest>>>;

impl Page {
    fn sync_page_motion(&self, reduce_motion: bool) {
        let script = crate::page_motion::configure(self.view.can_go_back().unwrap_or(false), reduce_motion);
        let _ = self.view.evaluate_script(&script);
    }
    fn exit_fullscreen(&self) -> wry::Result<()> {
        self.view.evaluate_script("if (document.fullscreenElement) document.exitFullscreen()")
    }
    fn split_pane(&self) -> crate::split::Pane {
        crate::split::Pane { hwnd: self.view.hwnd(), controller: self.view.controller(),
            surface: self.resize_surface.clone(),
            clip: self.clip.clone(), bounds: self.bounds.clone(), viewport: self.viewport.clone() }
    }
    fn set_window_bounds(&self, bounds: wry::Rect, scale: f64) -> wry::Result<()> {
        let position = bounds.position.to_physical::<i32>(scale);
        let size = bounds.size.to_physical::<i32>(scale);
        let next = [position.x, position.y, size.width, size.height];
        if self.bounds.get() != Some(next) {
            if let Some(target) = self.resize_surface.relocation_target() {
                if target == next {
                    // Keep the original renderer frozen until its snapshot arrives.
                    self.bounds.set(Some(next));
                    return Ok(());
                }
                // The completion commits a fixed destination. Finish it before
                // applying newer geometry so it cannot overwrite this layout.
                self.resize_surface.end();
            }
            if self.resize_surface.dragging() {
                self.resize_surface.resize(next)?;
                self.bounds.set(Some(next));
                return Ok(());
            }
            self.resize_surface.end();
            // Move the HWND before asking Chromium to reflow. Wry does these in
            // the opposite order, making visible edges wait on renderer work.
            unsafe { SetWindowPos(self.view.hwnd(), None, position.x, position.y,
                size.width, size.height, SWP_NOACTIVATE | SWP_NOZORDER)?; }
            self.bounds.set(Some(next));
        }
        Ok(())
    }
    fn sync_viewport(&self) -> wry::Result<()> {
        if self.resize_surface.dragging() { return Ok(()); }
        if let Some([_, _, width, height]) = self.bounds.get() {
            if self.viewport.get() != Some([width, height]) {
                // SAFETY: controller belongs to this live Page and runs on the
                // same UI thread. Coordinates are validated physical pixels.
                unsafe { self.view.controller().SetBounds(RECT {
                    left: 0, top: 0, right: width, bottom: height,
                })?; }
                self.viewport.set(Some([width, height]));
            }
        }
        Ok(())
    }
    fn show_in_place_of(&self, previous: &Page) -> windows::core::Result<()> {
        // Wry shows the container before enabling its renderer. Enable it first,
        // then swap both sibling HWNDs in one redraw without changing focus.
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
        // SAFETY: both pages belong to the same live window on this UI thread.
        unsafe {
            self.view.controller().SetIsVisible(true)?;
            let batch = BeginDeferWindowPos(2)?;
            let batch = DeferWindowPos(batch, self.view.hwnd(), None, 0, 0, 0, 0, flags | SWP_SHOWWINDOW)?;
            let batch = DeferWindowPos(batch, previous.view.hwnd(), None, 0, 0, 0, 0, flags | SWP_HIDEWINDOW)?;
            EndDeferWindowPos(batch)?;
            self.visible.set(true);
            previous.view.controller().SetIsVisible(false)?;
            previous.visible.set(false);
        }
        Ok(())
    }
    fn set_visible(&self, visible: bool) -> wry::Result<()> {
        if self.visible.get() != visible {
            self.view.set_visible(visible)?;
            self.visible.set(visible);
        }
        Ok(())
    }
    fn set_theme(&self, dark: bool) -> wry::Result<()> {
        if self.dark.get() != dark {
            self.view.set_theme(if dark {
                wry::Theme::Dark
            } else {
                wry::Theme::Light
            })?;
            self.view.set_background_color(if self.transparent { (0, 0, 0, 0) } else { surface_color(dark) })?;
            self.clip.set_dark(dark);
            self.dark.set(dark);
            self.error_page.set_theme(&self.view, dark);
        }
        Ok(())
    }
    fn set_zoom(&self, factor: f64) -> windows::core::Result<()> {
        crate::site::set_zoom_factor(&self.view, factor)?;
        self.zoom_default.set(factor);
        Ok(())
    }
    fn restore_zoom(&self, factor: f64) {
        if (self.zoom_default.get() - factor).abs() > 0.001
            || crate::site::zoom_factor(&self.view)
                .is_ok_and(|current| (current - factor).abs() > 0.001)
        {
            let _ = self.set_zoom(factor);
        }
    }
    /// Shows the page again after it slept, and resumes it explicitly. WebView2
    /// also resumes a suspended page when it becomes visible; doing both keeps
    /// the wake immediate and the state certain.
    fn wake(&self) -> bool {
        if !self.sleeping.get() {
            return false;
        }
        // SAFETY: the controller belongs to this live Page on the UI thread.
        if let Err(error) = self.view.webview().cast::<ICoreWebView2_3>().and_then(|web| unsafe { web.Resume() }) {
            eprintln!("Rove resume page: {error}");
            return false;
        }
        self.sleeping.set(false);
        true
    }
}
struct Peek {
    source_id: String,
    tab: Tab,
    page: Page,
    rect: Option<Rect>,
    shown: Cell<bool>,
    origin: Option<Point>,
    phase: PeekPhase,
    ticket: u64,
    surface: Option<String>,
    surface_sent: bool,
    opening_capture: bool,
    moving: bool,
}
#[derive(Clone, Copy)]
struct PageLayout {
    primary: Rect,
    secondary: Option<Rect>,
    sidebar: Option<Rect>,
    viewport: Option<crate::layout::Viewport>,
    live_resize: bool,
    sidebar_motion: bool,
}
/// The runtime state every page's events share. Bundled so registering a page
/// stays a short argument list as more event families move onto it.
#[derive(Clone)]
struct PageShared {
    web_popup_inbox: WebPopupInbox,
    peek_visible: Rc<Cell<bool>>,
    find_open: Rc<Cell<bool>>,
    downloads_open: Rc<Cell<bool>>,
    tab_switching: Rc<Cell<bool>>,
    downloads: Rc<RefCell<Downloads>>,
    download_ops: Rc<RefCell<HashMap<String, ICoreWebView2DownloadOperation>>>,
    download_sources: Rc<RefCell<HashMap<String, String>>>,
    save_path: crate::page_output::SavePath,
}
struct TabSwitcher {
    ids: Vec<String>,
    index: usize,
    show_at: Option<Instant>,
}

/// Tabs removed together by Clear or Close Others/Below, with the active tab
/// before the batch so the Undo toast can put everything back as it was.
struct UndoBatch {
    entries: Vec<(String, usize, Tab)>,
    previous_active: String,
    /// A blank tab that closing everything auto-created; undo takes it back.
    auto_created: Option<String>,
}
struct ExtensionView {
    ticket: uuid::Uuid,
    view: WebView,
    clip: WindowClip,
    fit_content: bool,
    ready: bool,
    visible: bool,
    size: Option<[u32; 2]>,
    next_measure: Option<Instant>,
}

struct ExtensionPopup {
    ticket: uuid::Uuid,
    removal: Option<extensions::Item>,
    completion: Option<extensions::Completion>,
}

struct PageScreenshot {
    ticket: uuid::Uuid,
    hwnd: HWND,
    id: String,
    url: String,
    title: String,
    copy: bool,
    deadline: Instant,
}

struct ScreenshotCard {
    ticket: String,
    title: String,
    png: Vec<u8>,
    bitmap: Option<Vec<u8>>,
    image: String,
    size: [f64; 2],
    flight: Option<crate::screenshot_preview::Flight>,
    visible: bool,
    handoff_by: Option<Instant>,
    auto_save: bool,
}

struct App {
    _instance: crate::instance::Instance,
    agent_tabs: Option<crate::agent_tabs::Tabs>,
    agent_data: PathBuf,
    codex_profile: PathBuf,
    codex_listener: Option<crate::codex_mcp::Listener>,
    cancelled_mcp_tab: Option<String>,
    codex_grant: Option<crate::codex_mcp::Grant>,
    updating: bool,
    update_task: Option<UpdateTask>,
    update_offer: Option<crate::updates::Offer>,
    downloaded_update: Option<crate::updates::DownloadedUpdate>,
    update_message: Option<String>,
    external_urls: Vec<String>,
    import_sources: Vec<crate::import::Source>,
    import_busy: bool,
    extensions_root: PathBuf,
    extension_candidate: Option<extensions::Prepared>,
    extension_preparation: Option<uuid::Uuid>,
    extension_preview: Option<extensions::Preview>,
    extension_progress: Option<extensions::Progress>,
    extension_popup: Option<ExtensionPopup>,
    extension_error: Option<String>,
    extension_view: Option<ExtensionView>,
    // Drop child controllers before their parent HWND and shared context.
    split_handle: Option<crate::split::SplitHandle>,
    sidebar_handle: Option<crate::sidebar::SidebarHandle>,
    resize_appearance: crate::resize_surface::Appearance,
    presented_split: Option<(String, String)>,
    split_entry_pending: bool,
    split_exit: Option<SplitExit>,
    split_exit_ticket: u64,
    page_menu_inbox: crate::page_menu::Inbox,
    page_menu: Option<crate::page_menu::Request>,
    page_menu_ticket: u64,
    page_menu_focus: Option<HWND>,
    screenshot_card: Option<ScreenshotCard>,
    pages: HashMap<String, Page>,
    fullscreen_page: Option<(String, isize)>,
    reader: Option<ReaderSession>,
    reader_available: HashMap<String, bool>,
    reader_request: Option<(String, String, u64)>,
    reader_epoch: u64,
    read_aloud: Option<ReadAloudSession>,
    read_aloud_ticket: u64,
    read_aloud_announcement: Option<(crate::read_aloud::Speech, Instant)>,
    data_clear: Option<BrowsingDataClear>,
    live_settings: Rc<RefCell<crate::settings::Settings>>,
    peek: Option<Peek>,
    peek_visible: Rc<Cell<bool>>,
    caption: Option<crate::caption::Caption>,
    glass_backdrop: Option<crate::glass::Backdrop>,
    thumbnails: crate::thumbnails::Cache,
    thumbnail_encoder: crate::capture::ThumbnailEncoder,
    tab_captures: crate::thumbnails::Captures,
    preview_captures: crate::thumbnails::Captures,
    next_tab_capture: Option<Instant>,
    tab_preview: Option<(String, Rect)>,
    tab_switcher: Option<TabSwitcher>,
    workspace_hint_tracking: bool,
    workspace_hints_visible: bool,
    tab_switching: Rc<Cell<bool>>,
    recent_tab_ids: RefCell<VecDeque<String>>,
    preview_renders: HashMap<String, PreviewRender>,
    preview_epoch: u64,
    find: Vec<(Option<model::FindPane>, crate::find::Session)>,
    find_generation: u64,
    find_target: Option<String>,
    find_open: Rc<Cell<bool>>,
    /// Tabs currently playing sound; Zigzag never treats those as stale.
    playing: std::collections::HashSet<String>,
    undo_batch: Option<UndoBatch>,
    downloads: Rc<RefCell<Downloads>>,
    /// Live WebView2 operations for pause/resume/cancel; dropped on completion.
    download_ops: Rc<RefCell<HashMap<String, ICoreWebView2DownloadOperation>>>,
    download_sources: Rc<RefCell<HashMap<String, String>>>,
    next_download_poll: Option<Instant>,
    checking_files: Cell<bool>,
    loading_download_thumbnails: bool,
    recheck_files: Cell<bool>,
    downloads_open: Rc<Cell<bool>>,
    download_popup_visible: bool,
    pending_download_review: Option<String>,
    popup: Option<WebView>,
    popup_ready: bool,
    popup_has_regions: bool,
    page_save: Option<crate::page_output::SaveRequest>,
    page_screenshot: Option<PageScreenshot>,
    popup_state: serde_json::Map<String, serde_json::Value>,
    permissions: permissions::Requests,
    permission_state: serde_json::Value,
    external_app: Option<(crate::external_uri::Request, Option<String>)>,
    web_popup_inbox: WebPopupInbox,
    permission_shown_at: Instant,
    ui: Option<WebView>,
    last_focused_view: Rc<Cell<HWND>>,
    window: Option<Window>,
    window_size: WindowSize,
    startup: Option<startup::FirstShow>,
    context: WebContext,
    /// Reuse the first WebView2 environment for every controller in the
    /// browsing profile. WebContext only stores its data path on Windows.
    web_environment: Option<ICoreWebView2Environment>,
    web_recovery: recovery::Recovery,
    website_language_failed: bool,
    // These settings are fixed when the WebView2 environments start.
    ui_args: String,
    web_args: String,
    font_fingerprint_protection: bool,
    devtools_mcp_from_env: bool,
    web_preference_failures: web_settings::StartupPreferenceFailures,
    state: State,
    storage: Storage,
    session_writer: crate::session_writer::SessionWriter,
    history_search: crate::history_search::Search,
    next_session_save: Option<Instant>,
    pending_publish: Cell<bool>,
    state_publisher: crate::state_snapshot::Publisher,
    proxy: EventLoopProxy<Event>,
    primary: Rect,
    secondary: Option<Rect>,
    pending_layout: Rc<Cell<Option<PageLayout>>>,
    layout_viewport: Option<crate::layout::Viewport>,
    sidebar_rect: Option<Rect>,
    sidebar_expected_width: Option<f64>,
    live_resize: bool,
    sidebar_motion: bool,
    overlay: bool,
    tab_drag_cutouts: [Option<Rect>; 2],
    quit_pending: bool,
    ready: bool,
    shell_frame: Option<(f64, f64)>,
    last_error: Option<String>,
    ui_data: PathBuf,
    glass: bool,
    /// Site icons fetched this session, one request per site.
    site_icons: crate::favicon::SiteIcons,
    /// A pre-upgrade session still holds upscaled icons; fetch each site once.
    icon_refresh: bool,
    /// At least one saved icon was actually replaced by that refresh.
    icon_refresh_found: bool,
    /// Zigzag `TabSleep`: pages waiting for a suspension turn, longest unseen
    /// first, and the thresholds this build runs with.
    sleep_queue: VecDeque<String>,
    sleep_thresholds: crate::sleep::Thresholds,
}
struct SplitExit {
    keeper: String,
    departing: String,
    ticket: u64,
    departed: bool,
    layout_ready: bool,
}
struct ReaderSession {
    id: String,
    url: String,
    original: Page,
    ticket: u64,
    ready: bool,
    closing: bool,
    transitioning: bool,
}
struct ReadAloudSession {
    id: String,
    hwnd: isize,
    url: String,
    playback: Option<crate::read_aloud::Speech>,
    deadline: Instant,
}
struct PreviewRender {
    view: WebView,
    error_page: Rc<crate::error_page::ErrorPage>,
    source: String,
    epoch: u64,
    loading: bool,
    load_deadline: Option<Instant>,
    next_capture: Option<Instant>,
}
pub fn run(update_message: Option<String>) -> Result<(), Box<dyn std::error::Error>> {
    let _browser_image = crate::update_install::hold_browser_image(&std::env::current_exe()?)?;
    // Keep the existing profile location so the rename preserves sessions and logins.
    let private = crate::inprivate::enabled();
    let temporary = private.then(crate::inprivate::Profile::create).transpose()?;
    let data = match &temporary {
        Some(profile) => profile.path.clone(),
        None => crate::codex_mcp::profile_dir().ok_or("无法定位用户数据目录")?,
    };
    let external_urls = crate::instance::startup_urls()?;
    let Some(mut instance) = crate::instance::Instance::claim(&data, &external_urls)? else { return Ok(()); };
    crate::codex_mcp::Listener::clear_stale_endpoint(&data);
    let mut storage = Storage::open(&data)?;
    // A malformed session is retained, and startup stops instead of overwriting it.
    let mut state = if private { crate::inprivate::state() } else { storage.load()? };
    let devtools_mcp_from_env = !private && std::env::var("ROVE_DEVTOOLS_MCP").as_deref() == Ok("1");
    let browsing_data = data.join("WebView2");
    let agent_data = data.join("AgentWebView2");
    let ui_data = data.join("UI");
    let web_preference_failures = web_settings::sync_startup_preferences(
        &ui_data, &browsing_data, &agent_data, &state.settings,
    );
    // Icons cached by an older build were stretched to 64 pixels and are soft;
    // the one-time refresh after the UI is ready re-fetches each saved site. The
    // marker is only written once that refresh found real icons, so an offline
    // first launch tries again next time.
    let icon_refresh = state.icons_need_upgrade();
    if !icon_refresh && state.icon_version != crate::favicon::ICON_VERSION {
        state.mark_icons_upgraded();
        storage.save(&state)?;
    }
    // Downloads that were running when the app quit become interruptions; the
    // repaired list is written back so a second launch shows the same thing.
    let downloads = Rc::new(RefCell::new(Downloads::load(
        storage.load_downloads().unwrap_or_default(),
    )));
    if let Err(e) = storage.save_downloads(&downloads.borrow().items) {
        eprintln!("Rove downloads: {e}");
    }
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    if !private {
        let agent_proxy = proxy.clone();
        if let Err(error) = crate::agent_bridge::start(move |request| agent_proxy.send_event(Event::Agent(request)).is_ok()) {
            eprintln!("Rove agent bridge disabled: {error}");
        }
    }
    let save_proxy = proxy.clone();
    let session_writer = crate::session_writer::SessionWriter::new(&data, move |error| {
        let _ = save_proxy.send_event(Event::StorageWriteError(error));
    })?;
    let history_search = if private {
        // No history index or background reader for a temporary profile.
        crate::history_search::Search::default()
    } else {
        let history_proxy = proxy.clone();
        crate::history_search::Search::new(data.clone(), move |request, result| {
            let _ = history_proxy.send_event(Event::HistorySearch(request, result));
        })?
    };
    let external_proxy = proxy.clone();
    instance.listen(move |urls| { let _ = external_proxy.send_event(Event::ExternalUrls(urls)); });
    // Zigzag `TabManager.sleepIdleTabs` runs on a timer; the same tick asks the
    // pages that have been out of sight for a while to give their memory back.
    {
        let sleep_proxy = proxy.clone();
        let every = crate::sleep::tick_interval();
        std::thread::spawn(move || loop {
            std::thread::sleep(every);
            if sleep_proxy.send_event(Event::SleepTick).is_err() {
                return;
            }
        });
    }
    let smooth_scrolling = !state.settings.reduce_motion && crate::resize_surface::system_animations_enabled();
    let mut app = App {
        _instance: instance,
        agent_tabs: None,
        agent_data,
        codex_profile: std::path::absolute(&data)?,
        codex_listener: None,
        cancelled_mcp_tab: None,
        codex_grant: None,
        updating: false,
        update_task: None,
        update_offer: None,
        downloaded_update: None,
        update_message,
        external_urls,
        import_sources: vec![],
        import_busy: false,
        extensions_root: std::path::absolute(data.join("Extensions"))?,
        extension_candidate: None,
        extension_preparation: None,
        extension_preview: None,
        extension_progress: None,
        extension_popup: None,
        extension_error: None,
        extension_view: None,
        split_handle: None,
        sidebar_handle: None,
        resize_appearance: crate::resize_surface::Appearance::default(),
        // A restored pair has no single-pane presentation to animate from.
        presented_split: state.active().and_then(|tab| tab.split_with.as_ref())
            .map(|other| (state.active_tab.clone(), other.clone())),
        split_entry_pending: false,
        split_exit: None,
        split_exit_ticket: 0,
        live_settings: Rc::new(RefCell::new(state.settings.clone())),
        data_clear: None,
        page_menu_inbox: Rc::default(),
        page_menu: None,
        page_menu_ticket: 0,
        page_menu_focus: None,
        screenshot_card: None,
        pages: HashMap::new(),
        fullscreen_page: None,
        reader: None,
        reader_available: HashMap::new(),
        reader_request: None,
        reader_epoch: 0,
        read_aloud: None,
        read_aloud_ticket: 0,
        read_aloud_announcement: None,
        peek: None,
        peek_visible: Rc::new(Cell::new(false)),
        caption: None,
        glass_backdrop: None,
        thumbnails: crate::thumbnails::Cache::default(),
        thumbnail_encoder: crate::capture::ThumbnailEncoder::new()?,
        tab_captures: crate::thumbnails::Captures::default(),
        preview_captures: crate::thumbnails::Captures::default(),
        next_tab_capture: None,
        tab_preview: None,
        tab_switcher: None,
        workspace_hint_tracking: false,
        workspace_hints_visible: false,
        tab_switching: Rc::default(),
        recent_tab_ids: RefCell::default(),
        preview_renders: HashMap::new(),
        preview_epoch: 0,
        find: Vec::new(),
        find_generation: 0,
        find_target: None,
        find_open: Rc::new(Cell::new(false)),
        playing: std::collections::HashSet::new(),
        undo_batch: None,
        downloads,
        download_ops: Rc::new(RefCell::new(HashMap::new())),
        download_sources: Rc::new(RefCell::new(HashMap::new())),
        web_popup_inbox: Default::default(),
        next_download_poll: None,
        checking_files: Cell::new(false),
        loading_download_thumbnails: false,
        recheck_files: Cell::new(false),
        downloads_open: Rc::new(Cell::new(false)),
        download_popup_visible: false,
        pending_download_review: None,
        popup: None,
        popup_ready: false,
        popup_has_regions: false,
        popup_state: serde_json::Map::new(),
        permissions: permissions::Requests::load(&storage)?,
        external_app: None,
        permission_state: json!({"type":"permissionState", "permissionPrompt":null, "permissionTabs":[]}),
        permission_shown_at: Instant::now(),
        page_save: None,
        page_screenshot: None,
        ui: None,
        last_focused_view: Rc::default(),
        window: None,
        window_size: storage.window_size().unwrap_or(WindowSize {
            width: 1280., height: 820., maximized: false,
        }),
        startup: None,
        context: WebContext::new(Some(browsing_data)),
        web_environment: None,
        web_recovery: Default::default(),
        website_language_failed: false,
        ui_args: browser_args(true, false, smooth_scrolling),
        web_args: browser_args(false, state.settings.devtools_mcp || devtools_mcp_from_env, smooth_scrolling),
        font_fingerprint_protection: state.settings.font_fingerprint_protection,
        devtools_mcp_from_env,
        web_preference_failures,
        state,
        storage,
        session_writer,
        history_search,
        next_session_save: None,
        pending_publish: Cell::new(false),
        state_publisher: crate::state_snapshot::Publisher::default(),
        proxy,
        primary: Rect::default(),
        secondary: None,
        pending_layout: Rc::new(Cell::new(None)),
        layout_viewport: None,
        sidebar_rect: None,
        sidebar_expected_width: None,
        live_resize: false,
        sidebar_motion: false,
        overlay: false,
        tab_drag_cutouts: [None; 2],
        quit_pending: false,
        ready: false,
        shell_frame: None,
        last_error: None,
        ui_data,
        glass: false,
        site_icons: crate::favicon::SiteIcons::default(),
        icon_refresh,
        icon_refresh_found: false,
        sleep_queue: VecDeque::new(),
        sleep_thresholds: crate::sleep::thresholds(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
impl App {
    fn permission_pane(&self, tab: &str) -> Option<(&Page, Rect)> {
        if self.fullscreen_page.is_some() || self.quit_pending || self.overlay || self.downloads_open.get() || self.space_form_open() || !self.state.onboarding.completed {
            return None;
        }
        let (page, rect) = if let Some(peek) = &self.peek {
            if peek.phase != PeekPhase::Open { return None; }
            (&peek.page, peek.rect?)
        } else {
            let rect = if tab == self.state.active_tab {
                self.primary
            } else if self.state.active()?.split_with.as_deref() == Some(tab) {
                self.secondary?
            } else {
                return None;
            };
            (self.pages.get(tab)?, rect)
        };
        (rect.valid() && rect.width > 0. && rect.height > 0. && page.visible.get()).then_some((page, rect))
    }

    fn publish_permission_rules(&self) {
        self.emit(json!({"type":"permissionRules", "rules": self.permissions.rules()}));
    }

    fn sync_permissions(&mut self) {
        self.permissions.reconcile(&self.state.settings.permission_defaults);
        if self.external_app.as_ref().is_some_and(|(request, _)| {
            !request.live() || self.peek.is_some() || !self.state.visible_tab(&request.tab)
                || self.permission_pane(&request.tab).is_none()
        }) {
            self.external_app = None;
        }
        if self.permissions.waiting.is_empty() && self.external_app.is_none()
            && self.permission_state["permissionPrompt"].is_null()
            && self.permission_state["permissionTabs"].as_array().is_some_and(Vec::is_empty) {
            return;
        }
        let tabs: std::collections::BTreeSet<_> = self.permissions.waiting.iter().map(|r| &r.tab).collect();
        let external = self.external_app.as_ref().and_then(|(request, name)| {
            let (_, rect) = self.permission_pane(&request.tab)?;
            Some(request.prompt(rect, name.as_deref()))
        });
        let prompt = external.or_else(|| self.permissions.waiting.iter().find_map(|request| {
            let (page, rect) = self.permission_pane(&request.tab)?;
            if !request.belongs_to(&page.permission_document) { return None; }
            Some(json!({
                "id": request.id, "scope": request.scope, "canRemember": request.scope.can_remember(),
                "remember": request.scope.kind.remembers_by_default(),
                "pane": {"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height},
                "waiting": self.permissions.waiting.len() - 1,
            }))
        }));
        let state = json!({"type":"permissionState", "permissionPrompt": prompt, "permissionTabs": tabs});
        if state["permissionPrompt"]["id"] != self.permission_state["permissionPrompt"]["id"] {
            self.permission_shown_at = Instant::now();
        }
        if state != self.permission_state {
            self.emit(state.clone());
            self.permission_state = state;
        }
    }

    fn update_permission_rule(&mut self, scope: permissions::Scope, allowed: Option<bool>) -> bool {
        if let Err(error) = self.permissions.update(&self.storage, scope.clone(), allowed) {
            self.error(format!("无法保存网站权限（{error}）"));
            self.publish_permission_rules();
            return false;
        }
        for page in self.pages.values()
            .chain(self.peek.iter().map(|peek| &peek.page))
            .chain(self.reader.iter().map(|reader| &reader.original)) {
            page.permission_document.forget(&scope);
        }
        self.publish_permission_rules();
        true
    }

    fn answer_permission(&mut self, id: &str, allowed: Option<bool>, remember: bool) {
        self.sync_permissions();
        if self.permission_state["permissionPrompt"]["id"].as_str() != Some(id)
            || (allowed == Some(true) && self.permission_shown_at.elapsed() < crate::external_uri::CONFIRM_DELAY) {
            return;
        }
        if self.external_app.as_ref().is_some_and(|(request, _)| request.id == id) {
            let (request, _) = self.external_app.take().unwrap();
            self.sync_permissions();
            if allowed == Some(true) {
                if let Err(error) = crate::external_uri::launch(&request.url) { self.error(error); }
            }
            return;
        }
        let Some(index) = self.permissions.waiting.iter().position(|request| request.id == id) else { return };
        let request = self.permissions.waiting.remove(index).unwrap();
        if let Some(allowed) = allowed {
            let remembered = remember && request.scope.can_remember()
                && self.update_permission_rule(request.scope.clone(), Some(allowed));
            request.answer(allowed, !remembered);
        }
        self.sync_permissions();
    }

    fn publish_default_browser(&self) {
        self.emit(json!({"type":"defaultBrowser","defaultBrowser":crate::default_browser::status()}));
    }
    fn open_external_urls(&mut self, event_loop: Option<&ActiveEventLoop>) {
        if !self.state.onboarding.completed || !self.ready { return; }
        for url in std::mem::take(&mut self.external_urls) { self.command(Command::New { url }, event_loop); }
    }
    fn confirm_quit(&mut self) -> bool {
        if self.quit_pending { return false; }
        self.close_page_menu();
        if !self.state.settings.ask_before_quit { return true; }
        self.close_extension_menu();
        if self.fullscreen_page.is_some() {
            if let Err(error) = self.restore_page_window(true).and_then(|_| self.sync_layout()) {
                self.error(error);
            }
        }
        self.finish_split_resize();
        self.dismiss_tab_preview();
        self.quit_pending = true;
        self.emit(json!({"type":"quitConfirmation","visible":true}));
        false
    }
    fn show_main_window(&mut self) {
        let Some(window) = &self.window else { return };
        let first = self.startup.take().is_some();
        window.set_visible(true);
        // winit caches visibility. A window hidden externally can still be
        // flagged as visible, in which case set_visible(true) does nothing.
        if window.is_visible() == Some(false) {
            if let Some(hwnd) = self.window_hwnd() {
                use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOW};
                let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
            }
        }
        if first && self.window_size.maximized {
            window.set_maximized(true);
        }
        if let Some(caption) = &self.caption {
            if let Err(e) = caption.refresh(window.scale_factor()) {
                self.error(e);
            }
        }
    }
    fn remember_window_size(&mut self) {
        let Some(window) = &self.window else { return };
        if self.startup.is_some() || self.fullscreen_page.is_some() || window.is_minimized() == Some(true) {
            return;
        }
        self.window_size.maximized = window.is_maximized();
        if !self.window_size.maximized {
            // Logical dimensions keep the same UI size when display scaling changes.
            let size = window.inner_size().to_logical::<f64>(window.scale_factor());
            if size.width >= 480. && size.height >= 400. {
                self.window_size.width = size.width;
                self.window_size.height = size.height;
            }
        }
    }
    fn update_window_frame(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let Some(window) = &self.window else {
            return Ok(());
        };
        let maximized = window.is_maximized();
        if self.ready {
            if let Some(ui) = &self.ui {
                let radius = if maximized { 0. } else { self.caption.as_ref().map_or(12., |c| c.radius()) };
                let inset = crate::caption::chrome_inset(maximized);
                // Avoid queueing identical scripts during a continuous resize.
                if self.shell_frame == Some((radius, inset)) { return Ok(()); }
                ui.evaluate_script(&format!(
                    "document.documentElement.style.setProperty('--radius-window', '{radius}px');document.documentElement.style.setProperty('--chrome-inset', '{inset}px')"
                ))?;
                self.shell_frame = Some((radius, inset));
            }
        }
        Ok(())
    }

    /// Keep the clear appearance, with a light native blur where supported.
    fn apply_glass(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let Some(window) = &self.window else {
            return Ok(());
        };
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Ok(());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        crate::glass::clear_system_backdrop(hwnd);
        if self.glass && self.glass_backdrop.is_none() {
            match crate::glass::Backdrop::new(hwnd, self.caption.as_ref().map_or(12., |c| c.radius())) {
                Ok(backdrop) => self.glass_backdrop = Some(backdrop),
                // Keep real clear transparency when Composition is unavailable.
                Err(error) => eprintln!("Rove background blur: {error}"),
            }
        }
        if let Some(backdrop) = &self.glass_backdrop {
            backdrop.set_enabled(self.glass)?;
        }
        if let Some(ui) = &self.ui {
            let color = if self.glass {
                (0, 0, 0, 0)
            } else {
                surface_color(self.state.theme == "dark")
            };
            ui.set_background_color(color)?;
        }
        Ok(())
    }

    fn emit(&self, value: serde_json::Value) {
        let message = HSTRING::from(value.to_string());
        if value["type"] != "shortcut" {
            if let Some(popup) = &self.popup {
                let _ = unsafe { popup.webview().PostWebMessageAsJson(&message) };
            }
        }
        if let Some(ui) = &self.ui {
            let _ = unsafe { ui.webview().PostWebMessageAsJson(&message) };
        }
    }
    fn error(&mut self, message: impl ToString) {
        let message = message.to_string();
        eprintln!("{message}");
        self.emit(json!({"type":"error","message":message}));
        self.last_error = Some(message)
    }
    fn publish(&self) {
        if self.ready {
            let id = &self.state.active_tab;
            let mut recent = self.recent_tab_ids.borrow_mut();
            if !id.is_empty() && recent.front() != Some(id) {
                recent.retain(|item| item != id);
                recent.push_front(id.clone());
                recent.truncate(24);
            }
            self.pending_publish.set(true);
        }
    }
    fn save(&mut self) {
        if crate::inprivate::enabled() { return; }
        // Bound the delay from the first edit; continuous activity cannot defer
        // a save indefinitely. Only clone/serialize once per batch.
        self.next_session_save.get_or_insert_with(|| Instant::now() + Duration::from_millis(150));
    }
    fn flush_session(&mut self) -> bool {
        if crate::inprivate::enabled() { return true; }
        self.next_session_save = None;
        self.session_writer.save(self.state.clone());
        if let Err(error) = self.session_writer.flush() {
            self.error(format!("保存会话失败：{error}"));
            return false;
        }
        true
    }
    fn publish_update(&self, report: crate::updates::Report) {
        let offer = self.update_offer.as_ref().filter(|_| matches!(report.phase, "ready" | "error"));
        self.emit(json!({"type":"updateStatus","phase":report.phase,"channel":report.channel,
            "source":self.state.settings.update_source().as_str(),"version":report.version,"message":report.message,
            "offerId":offer.map(|offer| &offer.id), "hasDriveDownload":offer.is_some_and(|offer| offer.drive_url().is_some())}));
    }
    /// One-time: replace icons an older build enlarged to 64 pixels. Each saved
    /// site is asked for its own icon in the background and the replacements
    /// arrive in small batches, so the sidebar fills in instead of freezing.
    fn refresh_saved_icons(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut targets: Vec<(String, String)> = Vec::new();
        let urls = self
            .state
            .tabs
            .iter()
            .map(|tab| &tab.url)
            .chain(self.state.pins.iter().map(|mark| &mark.url))
            .chain(self.state.favorites.iter().map(|mark| &mark.url));
        for url in urls {
            let Some(origin) = crate::favicon::origin_of(url) else {
                continue;
            };
            if !seen.insert(origin.clone()) || !self.site_icons.begin(&origin) {
                continue;
            }
            targets.push((origin, url.clone()));
        }
        if targets.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let mut batch = Vec::new();
            for (origin, url) in targets {
                batch.push((origin, crate::favicon::site_icon(&url)));
                if batch.len() >= 4
                    && proxy
                        .send_event(Event::IconsRefreshed(std::mem::take(&mut batch)))
                        .is_err()
                {
                    return;
                }
            }
            if !batch.is_empty() {
                let _ = proxy.send_event(Event::IconsRefreshed(batch));
            }
            // An empty batch ends the refresh; the host then decides whether the
            // session may record the upgrade (offline launches retry next time).
            let _ = proxy.send_event(Event::IconsRefreshed(Vec::new()));
        });
    }
    /// Fetches the icons a loaded page declares at their own resolution; the
    /// WebView2 capture that already arrived stays as the instant fallback.
    fn start_site_icon(&mut self, id: String, page_url: String, links: Vec<crate::favicon::Link>) {
        let Some(origin) = crate::favicon::origin_of(&page_url) else {
            return;
        };
        if links.is_empty() {
            return;
        }
        if let Some(icon) = self.site_icons.known(&origin).cloned() {
            // Another page of this site already produced its icon; reuse it.
            if self.state.cache_page_icon(&id, &page_url, icon) {
                self.save();
                self.publish();
            }
            return;
        }
        if !self.site_icons.begin(&origin) {
            return;
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let icon = crate::favicon::resolve(&links, &page_url);
            let _ = proxy.send_event(Event::SiteIcon(id, page_url, icon));
        });
    }
    fn page(&self) -> Option<&WebView> {
        self.current_page().map(|page| &page.view)
    }
    fn current_page(&self) -> Option<&Page> {
        if let Some((id, hwnd)) = &self.fullscreen_page {
            if let Some(page) = self.page_with_handle(id, *hwnd) {
                return Some(page);
            }
        }
        self.peek
            .as_ref()
            .map(|p| &p.page)
            .or_else(|| self.pages.get(&self.state.active_tab))
    }
    fn page_with_handle(&self, id: &str, hwnd: isize) -> Option<&Page> {
        self.peek.as_ref().filter(|peek| peek.tab.id == id).map(|peek| &peek.page)
            .or_else(|| self.pages.get(id))
            .filter(|page| page.view.hwnd().0 as isize == hwnd)
    }
    fn owns_webview(&self, id: &str, hwnd: isize) -> bool {
        self.page_with_handle(id, hwnd).is_some() || self.reader.as_ref().is_some_and(|reader| {
            reader.id == id && reader.original.view.hwnd().0 as isize == hwnd
        })
    }
    fn can_present_fullscreen(&self, id: &str, hwnd: isize) -> bool {
        self.page_with_handle(id, hwnd).is_some_and(|page| page.visible.get())
            && self.state.onboarding.completed && !self.space_form_open()
            && !self.overlay && !self.quit_pending
            && self.peek.as_ref().map_or_else(
                || self.state.visible_tab(id),
                |peek| peek.tab.id == id && peek.phase == PeekPhase::Open,
            )
    }
    fn page_fullscreen_changed(&mut self, id: String, hwnd: isize, entered: bool) -> Result<(), Box<dyn std::error::Error>> {
        let source = (id, hwnd);
        if !entered {
            if self.fullscreen_page.as_ref() == Some(&source) {
                self.restore_page_window(false)?;
                self.sync_layout()?;
            }
            return Ok(());
        }
        if self.fullscreen_page.as_ref() == Some(&source) { return Ok(()); }
        if self.fullscreen_page.is_some() || !self.can_present_fullscreen(&source.0, hwnd) {
            if let Some(page) = self.page_with_handle(&source.0, hwnd) { page.exit_fullscreen()?; }
            return Ok(());
        }
        self.finish_split_resize();
        self.dismiss_tab_preview();
        self.close_extension_menu();
        if let Some(handle) = &self.split_handle { handle.configure(None)?; }
        if let Some(handle) = &self.sidebar_handle { handle.configure(None)?; }
        let Some(window) = &self.window else { return Ok(()); };
        self.fullscreen_page = Some(source);
        if let Some(caption) = &self.caption { caption.set_fullscreen(true); }
        // Raise the selected pane before its bounds overlap its sibling.
        if self.secondary.is_some() { self.raise_fullscreen_surface(false)?; }
        window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        self.sync_layout()?;
        if let Some(view) = self.page() { view.focus()?; }
        Ok(())
    }
    fn restore_page_window(&mut self, exit_element: bool) -> Result<(), Box<dyn std::error::Error>> {
        let Some((id, hwnd)) = self.fullscreen_page.take() else { return Ok(()); };
        if exit_element {
            if let Some(page) = self.page_with_handle(&id, hwnd) { let _ = page.exit_fullscreen(); }
        }
        if let Some(caption) = &self.caption { caption.set_fullscreen(false); }
        if let Some(window) = &self.window {
            window.set_fullscreen(None);
            if let Some(caption) = &self.caption {
                caption.restore_maximized_bounds()?;
                caption.refresh(window.scale_factor())?;
            }
        }
        // The queued Resized event arrives after the first restored layout.
        // Avoid briefly putting a pane at the monitor-sized split coordinates.
        if self.secondary.is_some() { self.resize_page_slots(); }
        Ok(())
    }
    fn resize_page_slots(&mut self) {
        if let Some(w) = &self.window {
            let size = w.inner_size().to_logical::<f64>(w.scale_factor());
            let current = crate::layout::Viewport { width: size.width, height: size.height };
            if current.valid() {
                if let Some(previous) = self.layout_viewport {
                    (self.primary, self.secondary) = crate::layout::resized(
                        self.primary, self.secondary, previous, current,
                        self.state.sidebar_width, self.state.sidebar_collapsed || self.state.settings.horizontal_tabs,
                        self.state.settings.sidebar_right,
                        self.state.active_split_ratio(),
                    );
                }
                self.layout_viewport = Some(current);
                // The pages reflow now, even if the shell's JS is busy.
                self.live_resize = true;
            }
        }
    }
    fn reconcile_page_fullscreen(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if self.fullscreen_page.as_ref().is_some_and(|(id, hwnd)| !self.can_present_fullscreen(id, *hwnd)) {
            self.restore_page_window(true)?;
        }
        Ok(())
    }
    fn page_output_target(&self, print: bool) -> Option<&Page> {
        if self.quit_pending || self.space_form_open() {
            return None;
        }
        // Like Zigzag, print the visible Peek or Reader, and save the active
        // tab's original document even while its Reader view is open.
        if print {
            if let Some(peek) = self.peek.as_ref().filter(|peek| peek.phase != PeekPhase::Closing) {
                let page = &peek.page;
                return (page.visible.get() && model::is_web(&page.url) && !page.error_page.is_failed())
                    .then_some(page);
            }
        }
        let tab = self.state.active()?;
        let page = self.pages.get(&tab.id)?;
        let reader = self.reader.as_ref().filter(|reader| reader.id == tab.id);
        let page = match reader {
            Some(reader) if !print || !reader.ready => &reader.original,
            _ => page,
        };
        (model::is_web(&page.url) && !page.error_page.is_failed()).then_some(page)
    }
    fn window_hwnd(&self) -> Option<HWND> {
        let RawWindowHandle::Win32(handle) = self.window.as_ref()?.window_handle().ok()?.as_raw() else {
            return None;
        };
        Some(HWND(handle.hwnd.get() as *mut _))
    }
    fn screenshot_page(&self, source: HWND) -> Option<(&model::Tab, &Page)> {
        let (id, page) = self.page_menu_page(source)?;
        let tab = if let Some(peek) = &self.peek {
            (peek.phase == PeekPhase::Open).then_some(&peek.tab)?
        } else {
            self.state.tabs.iter().find(|tab| tab.id == id)?
        };
        (page.visible.get() && !tab.loading && model::is_web(&tab.url) && !page.error_page.is_failed())
            .then_some((tab, page))
    }
    fn start_screenshot(&mut self, source: Option<HWND>, copy: bool) {
        if self.quit_pending || self.space_form_open() || self.page_screenshot.is_some() || self.page_save.is_some()
            || self.screenshot_card.as_ref().is_some_and(|card| card.auto_save)
        {
            return;
        }
        let source = source.or_else(|| self.page().map(|view| view.hwnd()));
        let Some((tab, page)) = source.and_then(|source| self.screenshot_page(source)) else {
            self.toast("当前网页无法截图", None);
            return;
        };
        let request = PageScreenshot {
            ticket: uuid::Uuid::new_v4(),
            hwnd: page.view.hwnd(),
            id: tab.id.clone(),
            url: tab.url.clone(),
            title: tab.title.clone(),
            copy,
            deadline: Instant::now() + Duration::from_secs(10),
        };
        let ticket = request.ticket;
        let proxy = self.proxy.clone();
        match crate::capture::screenshot(&page.view, move |result| {
            let _ = proxy.send_event(Event::PageScreenshotReady(ticket, result));
        }) {
            Ok(()) => self.page_screenshot = Some(request),
            Err(_) => self.toast("无法截取网页", None),
        }
    }
    fn finish_screenshot(&mut self, ticket: uuid::Uuid, result: Result<crate::capture::Screenshot, String>) {
        if !self.page_screenshot.as_ref().is_some_and(|request| request.ticket == ticket) {
            return;
        }
        let Some(request) = self.page_screenshot.take() else { return };
        if self.quit_pending || self.window.is_none() {
            return;
        }
        if !self.screenshot_page(request.hwnd).is_some_and(|(tab, _)| tab.id == request.id && tab.url == request.url) {
            self.toast("网页已切换，请重新截图", None);
            return;
        }
        let Ok(crate::capture::Screenshot { png, bitmap, preview }) = result else {
            self.toast("无法截取网页", None);
            return;
        };
        let Some(owner) = self.window_hwnd() else { return };
        self.dismiss_screenshot_card();
        if request.copy {
            self.copy_screenshot(owner, &png, bitmap.as_deref());
        }
        let Some(preview) = preview.filter(|_| self.popup_ready) else {
            if !request.copy {
                self.save_screenshot(&request.title, &png);
            }
            return;
        };
        let scale = self.window.as_ref().map_or(1.0, |window| window.scale_factor());
        let flight = if self.resize_appearance.reduce_motion || self.state.settings.reduce_motion
            || !self.state.settings.animation_enabled("screenshot") {
            None
        } else {
            crate::screenshot_preview::Flight::show(owner, request.hwnd, scale, &preview, self.fullscreen_page.is_some()).ok()
        };
        self.screenshot_card = Some(ScreenshotCard {
            ticket: ticket.to_string(), title: request.title, png, bitmap,
            size: crate::screenshot_preview::card_size(preview.size), image: preview.image,
            flight, visible: false, handoff_by: None, auto_save: !request.copy,
        });
    }
    fn copy_screenshot(&self, owner: HWND, png: &[u8], bitmap: Option<&[u8]>) {
        let copied = bitmap.is_some_and(|bitmap| crate::clipboard::write_screenshot(owner, png, bitmap).is_ok());
        self.toast(if copied { "网页截图已复制到剪贴板" } else { "无法复制网页截图" }, None);
    }
    fn save_screenshot(&self, title: &str, png: &[u8]) {
        if self.quit_pending { return; }
        let Some(owner) = self.window_hwnd() else { return };
        let message = match crate::page_output::screenshot_destination(owner, title, &self.state.settings.language) {
            Ok(None) => return,
            Ok(Some(path)) if crate::page_output::save_screenshot(&path, png).is_ok() => "网页截图已保存",
            _ => "无法保存网页截图",
        };
        self.toast(message, None);
    }
    fn emit_screenshot_card(&self, preview: serde_json::Value) {
        if let Some(popup) = &self.popup {
            let event = json!({"type":"screenshotPreview", "screenshotPreview":preview});
            let _ = unsafe { popup.webview().PostWebMessageAsJson(&HSTRING::from(event.to_string())) };
        }
    }
    fn dismiss_screenshot_card(&mut self) {
        if self.screenshot_card.take().is_some_and(|card| card.visible) {
            self.emit_screenshot_card(serde_json::Value::Null);
            let _ = self.raise_fullscreen_surface(self.page_menu.is_some());
        }
    }
    fn screenshot_card_action(&mut self, ticket: &str, action: &str) {
        let Some(card) = self.screenshot_card.as_mut().filter(|card| card.visible && card.ticket == ticket) else { return };
        match action {
            "shown" => {
                card.flight.take();
                card.handoff_by = None;
                if std::mem::take(&mut card.auto_save) {
                    if let Some(card) = &self.screenshot_card { self.save_screenshot(&card.title, &card.png); }
                }
            }
            "dismiss" => self.dismiss_screenshot_card(),
            "copy" => {
                if let (Some(owner), Some(card)) = (self.window_hwnd(), &self.screenshot_card) {
                    self.copy_screenshot(owner, &card.png, card.bitmap.as_deref());
                }
            }
            "save" => {
                if let Some(card) = &self.screenshot_card { self.save_screenshot(&card.title, &card.png); }
            }
            _ => {}
        }
    }
    fn advance_screenshot_card(&mut self) -> Option<Instant> {
        let card = self.screenshot_card.as_mut()?;
        let now = Instant::now();
        if card.visible {
            let deadline = card.handoff_by?;
            if now < deadline { return Some(deadline); }
            let ticket = card.ticket.clone();
            self.screenshot_card_action(&ticket, "shown");
            return None;
        }
        if let Some(flight) = &card.flight {
            match flight.advance(now) {
                crate::screenshot_preview::Step::Moving(next) => return Some(next),
                crate::screenshot_preview::Step::Interrupted => { card.flight.take(); }
                crate::screenshot_preview::Step::Landed => {}
            }
        }
        card.visible = true;
        let deadline = now + Duration::from_millis(300);
        card.handoff_by = Some(deadline);
        let preview = json!({
            "ticket":card.ticket, "title":card.title, "image":card.image, "width":card.size[0], "height":card.size[1],
            "canCopy":card.bitmap.is_some(),
            "right":crate::screenshot_preview::RIGHT, "bottom":crate::screenshot_preview::BOTTOM,
        });
        let _ = self.raise_fullscreen_surface(self.page_menu.is_some());
        self.emit_screenshot_card(preview);
        Some(deadline)
    }
    fn publish_reader(&self) {
        let id = self.reader.as_ref().filter(|r| r.ready).map(|r| r.id.as_str());
        let rect = id.and_then(|id| if id == self.state.active_tab { Some(self.primary) }
            else if self.state.active().and_then(|t| t.split_with.as_deref()) == Some(id) { self.secondary } else { None });
        self.emit(json!({"type":"readerState", "reader": {
            "id":id, "closing":self.reader.as_ref().is_some_and(|r| r.closing), "waiting":self.reader_request.as_ref().map(|r| &r.0),
            "available":self.reader_available.iter().filter(|(_, available)| **available).map(|(id, _)| id).collect::<Vec<_>>(),
            "rect":rect.map(|r| json!({"x":r.x,"y":r.y,"width":r.width,"height":r.height}))
        }}));
    }
    fn publish_read_aloud(&self) {
        let speech = self.read_aloud.as_ref().map(|session| {
            let phase = match &session.playback {
                None => "loading",
                Some(speech) if speech.paused => "paused",
                Some(_) => "speaking",
            };
            json!({"id":session.id,"phase":phase})
        });
        self.emit(json!({"type":"readAloudState","readAloud":speech}));
    }
    fn stop_read_aloud(&mut self) {
        if self.read_aloud.take().is_some() {
            self.publish_read_aloud();
        }
    }
    fn announce_read_aloud_setting(&mut self) {
        self.stop_read_aloud();
        self.read_aloud_announcement.take();
        let settings = &self.state.settings;
        let text = crate::read_aloud::setting_announcement(settings.read_aloud_enabled, &settings.language);
        match crate::read_aloud::Speech::start(&text, settings.read_aloud_rate) {
            Ok(Some(speech)) => {
                self.read_aloud_announcement = Some((speech, Instant::now() + Duration::from_millis(250)));
            }
            Ok(None) => {}
            Err(_) => self.toast(crate::read_aloud::PLAYBACK_ERROR, None),
        }
    }
    fn read_aloud_page(&self, id: &str, hwnd: isize) -> Option<&Page> {
        if !self.state.settings.read_aloud_enabled { return None; }
        let page = self.page_with_handle(id, hwnd)?;
        let visible = self.peek.as_ref().map_or_else(
            || self.state.visible_tab(id),
            |peek| peek.tab.id == id && peek.phase == PeekPhase::Open,
        );
        let reader_ready = self.reader.as_ref().is_none_or(|reader| {
            reader.id != id || (reader.ready && !reader.closing)
        });
        (visible && page.visible.get() && reader_ready && model::is_web(&page.url)
            && !page.error_page.is_failed()).then_some(page)
    }
    fn read_aloud_source_valid(&self, session: &ReadAloudSession) -> bool {
        self.read_aloud_page(&session.id, session.hwnd).is_some_and(|page| page.url == session.url)
    }
    fn toggle_read_aloud(&mut self, id: Option<String>) {
        if !self.state.settings.read_aloud_enabled || self.quit_pending || self.space_form_open() { return; }
        if self.read_aloud.as_ref().is_some_and(|session| !self.read_aloud_source_valid(session)) {
            self.stop_read_aloud();
        }
        if let Some(session) = self.read_aloud.as_mut().filter(|session| id.as_ref().is_none_or(|id| id == &session.id)) {
            match session.playback.as_mut().map(|speech| speech.toggle_pause()) {
                Some(Ok(())) => self.publish_read_aloud(),
                Some(Err(_)) => self.read_aloud_failed(crate::read_aloud::PLAYBACK_ERROR),
                None => self.stop_read_aloud(),
            }
            return;
        }
        let id = id.unwrap_or_else(|| {
            if let Some(peek) = &self.peek { return peek.tab.id.clone(); }
            if let Some(other) = self.state.active().and_then(|tab| tab.split_with.as_ref()) {
                let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
                if self.pages.get(other).is_some_and(|page| unsafe {
                    let hwnd = page.view.hwnd();
                    GetGUIThreadInfo(0, &mut info).is_ok()
                        && (hwnd == info.hwndFocus || IsChild(hwnd, info.hwndFocus).as_bool())
                }) {
                    return other.clone();
                }
            }
            self.state.active_tab.clone()
        });
        let page = self.peek.as_ref().filter(|peek| peek.tab.id == id).map(|peek| &peek.page)
            .or_else(|| self.pages.get(&id));
        if let Some(page) = page {
            self.start_read_aloud(id, page.view.hwnd().0 as isize, None);
        }
    }
    fn start_read_aloud(&mut self, id: String, hwnd: isize, selection: Option<String>) {
        let Some(page) = self.read_aloud_page(&id, hwnd) else { return; };
        let core = page.view.webview();
        let url = page.url.clone();
        let reader = self.reader.as_ref().is_some_and(|reader| reader.id == id);
        self.read_aloud_announcement.take();
        self.read_aloud_ticket += 1;
        let ticket = self.read_aloud_ticket;
        self.read_aloud = Some(ReadAloudSession {
            id, hwnd, url: url.clone(), playback: None, deadline: Instant::now() + Duration::from_secs(5),
        });
        self.publish_read_aloud();
        let proxy = self.proxy.clone();
        crate::read_aloud::extract(&core, (!reader).then_some(url.as_str()), selection, move |text| {
            let _ = proxy.send_event(Event::ReadAloudText(ticket, text));
        });
    }
    fn read_aloud_failed(&mut self, message: &str) {
        self.stop_read_aloud();
        self.toast(message, None);
    }
    fn advance_read_aloud(&mut self, now: Instant) -> Option<Instant> {
        if let Some((speech, due)) = &mut self.read_aloud_announcement {
            if now < *due { return Some(*due); }
            match speech.finished() {
                Ok(false) => {
                    *due = now + Duration::from_millis(250);
                    return Some(*due);
                }
                Ok(true) => {}
                Err(_) => self.toast(crate::read_aloud::PLAYBACK_ERROR, None),
            }
            self.read_aloud_announcement.take();
        }
        let session = self.read_aloud.as_ref()?;
        if !self.read_aloud_source_valid(session) {
            self.stop_read_aloud();
            return None;
        }
        if now < session.deadline { return Some(session.deadline); }
        match session.playback.as_ref().map(|speech| speech.finished()) {
            Some(Ok(false)) => {
                let due = now + Duration::from_millis(250);
                self.read_aloud.as_mut()?.deadline = due;
                Some(due)
            }
            Some(Ok(true)) => { self.stop_read_aloud(); None }
            Some(Err(_)) => {
                self.read_aloud_failed(crate::read_aloud::PLAYBACK_ERROR);
                None
            }
            None => {
                self.read_aloud_failed("无法读取当前网页的文本。");
                None
            }
        }
    }
    fn probe_reader(&self, id: &str, url: &str) {
        if self.reader.as_ref().is_some_and(|r| r.id == id) { return; }
        let Some(page) = self.pages.get(id).filter(|p| p.url == url) else { return; };
        let proxy = self.proxy.clone();
        let (id, url) = (id.to_string(), url.to_string());
        crate::reader::probe(&page.view.webview(), &url.clone(), move |available| {
            let _ = proxy.send_event(Event::ReaderAvailable(id.clone(), url.clone(), available));
        });
    }
    fn start_reader_extract(&self, id: &str, url: &str, epoch: u64) {
        let Some(page) = self.pages.get(id).filter(|p| p.url == url) else { return; };
        let proxy = self.proxy.clone();
        let (id, url) = (id.to_string(), url.to_string());
        crate::reader::extract(&page.view.webview(), &url.clone(), move |article| {
            let _ = proxy.send_event(Event::ReaderArticle(id.clone(), url.clone(), epoch, article));
        });
    }
    fn toggle_reader(&mut self, id: Option<&str>) {
        if id.is_some_and(|id| !self.state.visible_tab(id)) { return; }
        let current = self.reader.as_ref().map(|reader| reader.id.as_str())
            .or_else(|| self.reader_request.as_ref().map(|request| request.0.as_str()));
        if id.is_some() && current.is_some() && current != id {
            self.close_reader();
        } else if self.reader.as_ref().is_some_and(|r| r.closing) {
            self.animate_reader(true);
            self.focus_page_or_ui();
            return;
        } else if current.is_some() {
            self.dismiss_reader();
            return;
        }
        if self.peek.is_some() { return; }
        let id = id.unwrap_or(&self.state.active_tab);
        let Some(tab) = self.state.tabs.iter().find(|t| t.id == id && model::is_web(&t.url)).cloned() else { return; };
        self.reader_epoch += 1;
        self.reader_request = Some((tab.id.clone(), tab.url.clone(), self.reader_epoch));
        let proxy = self.proxy.clone();
        let epoch = self.reader_epoch;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(10));
            let _ = proxy.send_event(Event::ReaderDeadline(epoch));
        });
        self.publish_reader();
        if tab.loading { self.toast("网页加载完成后打开阅读模式", None); }
        else { self.start_reader_extract(&tab.id, &tab.url, self.reader_epoch); }
    }
    fn dismiss_reader(&mut self) {
        if self.reader.as_ref().is_some_and(|r| r.closing) { return; }
        if self.reader.as_ref().is_some_and(|r| r.ready) {
            self.close_find(true);
            self.animate_reader(false);
        } else {
            self.close_reader();
            if let Err(e) = self.sync() { self.error(e); }
            self.focus_page_or_ui();
        }
    }
    fn animate_reader(&mut self, opening: bool) {
        let Some(reader) = self.reader.as_mut() else { return; };
        self.reader_epoch += 1;
        let ticket = self.reader_epoch;
        reader.ticket = ticket;
        reader.ready = true;
        reader.closing = !opening;
        reader.transitioning = true;
        let script = crate::reader::motion_script(opening, self.resize_appearance.reduce_motion, &self.state.settings);
        let proxy = self.proxy.clone();
        let result = self.pages.get(&reader.id).map(|page| page.view.evaluate_script_with_callback(&script, move |value| {
            let Ok(duration) = serde_json::from_str::<u64>(&value) else {
                let _ = proxy.send_event(Event::ReaderMotionFailed(ticket));
                return;
            };
            let delay = duration.min(300) + 32;
            let proxy = proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(delay));
                let _ = proxy.send_event(Event::ReaderMotionDone(ticket, opening));
            });
        }));
        // A renderer failure must never strand a transparent/inert controller.
        let proxy = self.proxy.clone();
        let fallback = if matches!(result, Some(Ok(()))) { 1000 } else { 0 };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(fallback));
            let _ = proxy.send_event(Event::ReaderMotionFailed(ticket));
        });
        if opening {
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(450));
                let _ = proxy.send_event(Event::ReaderResources(ticket, 0));
            });
        }
        if let Err(e) = self.sync_layout() { self.error(e); }
    }
    /// Swap only the displayed controller. The original DOM, form and scroll
    /// remain alive; all existing layout, split, find and capture paths use Reader.
    fn close_reader(&mut self) {
        self.reader_request = None;
        self.reader_epoch += 1;
        if let Some(mut reader) = self.reader.take() {
            self.close_page_menu();
            self.close_find(true);
            self.finish_split_resize();
            if let Some(handle) = &self.split_handle { let _ = handle.configure(None); }
            if let Some(handle) = &self.sidebar_handle { let _ = handle.configure(None); }
            if let Some(page) = self.pages.remove(&reader.id) {
                let _ = page.set_visible(false);
                reader.original.thumbnail_version = page.thumbnail_version + 1;
            }
            self.pages.insert(reader.id.clone(), reader.original);
            self.invalidate_thumbnail(&reader.id);
        }
        self.publish_reader();
        if let Err(e) = self.sync_layout() { self.error(e); }
    }
    fn apply_reader_preferences(&mut self, preferences: crate::reader::Preferences) {
        if !preferences.valid() { self.error("阅读偏好无效"); return; }
        if let Some(reader) = &self.reader {
            if let Some(page) = self.pages.get(&reader.id) { let _ = page.view.evaluate_script(&preferences.script()); }
        }
        self.state.reader_preferences = preferences;
        self.save();
        self.publish();
    }
    fn show_reader(&mut self, id: String, url: String, article: crate::reader::Article) -> Result<(), Box<dyn std::error::Error>> {
        if article.url != url || !model::is_web(&url) { return Err("阅读内容的地址已变化".into()); }
        self.close_find(true);
        self.dismiss_tab_preview();
        self.finish_split_resize();
        if let Some(handle) = &self.split_handle { handle.configure(None)?; }
        if let Some(handle) = &self.sidebar_handle { handle.configure(None)?; }
        let proxy = self.proxy.clone();
        let reader_id = id.clone();
        let source_id = reader_id.clone();
        let initial_document = Cell::new(true);
        let ticket = self.reader_epoch;
        let view = browsing_webview(&mut self.context, self.web_environment.clone(), self.web_args.clone(), self.font_fingerprint_protection)
            .with_visible(false).with_focused(false).with_javascript_disabled()
            .with_transparent(true)
            .with_theme(if self.state.theme == "dark" { wry::Theme::Dark } else { wry::Theme::Light })
            .with_navigation_handler(move |target| {
                // wry turns with_html into one data: document on Windows. Only
                // that initial load is allowed; article links never load data.
                if initial_document.get() && (target == "about:blank" || target.starts_with("data:text/html")) {
                    initial_document.set(false);
                    return true;
                }
                if model::is_web(&target) { let _ = proxy.send_event(Event::ReaderLink(reader_id.clone(), target)); }
                false
            })
            .with_new_window_req_handler({
                let proxy = self.proxy.clone();
                move |target, _| {
                    if model::is_web(&target) { let _ = proxy.send_event(Event::Open(source_id.clone(), target)); }
                    wry::NewWindowResponse::Deny
                }
            })
            .with_on_page_load_handler({
                let proxy = self.proxy.clone();
                move |event, _| {
                    if matches!(event, PageLoadEvent::Finished) { let _ = proxy.send_event(Event::ReaderReady(ticket)); }
                }
            })
            .with_html(crate::reader::html(&article, &self.state.reader_preferences, &self.state.settings.language))
            .build_as_child(self.window.as_ref().ok_or("窗口尚未就绪")?)?;
        self.remember_web_environment(&view)?;
        // Reveal at DOM readiness, without waiting for slow article images.
        let proxy = self.proxy.clone();
        let handler = DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
            let _ = proxy.send_event(Event::ReaderReady(ticket));
            Ok(())
        }));
        unsafe { view.webview().cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(&handler, &mut 0)?; }
        self.track_webview_focus(&view)?;
        self.register_page_menu(&view);
        register_accelerators(&view, self.proxy.clone(), self.find_open.clone(), self.peek_visible.clone(), self.downloads_open.clone(), self.tab_switching.clone(), self.live_settings.clone(), None)?;
        let error_page = crate::error_page::install(&view, self.state.theme == "dark", &self.state.settings.language)?;
        let page = Page {
            permission_document: Default::default(),
            agent_frames: Rc::default(),
            media: Rc::default(),
            resize_surface: Rc::new(crate::resize_surface::Surface::new(view.hwnd(), Some(view.webview()), self.resize_appearance)),
            view, url: url.clone(), clip: Rc::new(WindowClip::default()), save_path: Default::default(),
            thumbnail_version: 0, thumbnail_attempt: None,
            visible: Cell::new(false), bounds: Rc::new(Cell::new(None)), viewport: Rc::new(Cell::new(None)),
            dark: Cell::new(self.state.theme == "dark"), transparent: true, zoom_default: Cell::new(1.0),
            navigation: Rc::new(NavigationPolicy { external_document: Default::default(), bookmarked: Cell::new(false), current: RefCell::new(url.clone()), host_navigation: Cell::new(false) }),
            error_page, renderer: Default::default(),
            sleeping: Rc::new(Cell::new(false)), sleep_pending: Rc::new(Cell::new(false)), sleep_failed_at: Cell::new(None),
        };
        if let Some(original) = self.pages.insert(id.clone(), page) {
            if let Some(page) = self.pages.get_mut(&id) { page.thumbnail_version = original.thumbnail_version + 1; }
            self.reader = Some(ReaderSession { id: id.clone(), url, original, ticket, ready: false, closing: false, transitioning: true });
        }
        self.invalidate_thumbnail(&id);
        self.sync()?;
        self.publish_reader();
        self.focus_page_or_ui();
        Ok(())
    }
    /// Closes the find session and (unless another page takes over silently)
    /// tells the trusted UI, so both the shell and the floating layer hide the
    /// bar. Zigzag's `FindBar.hide` also clears the page's highlights, which
    /// `ICoreWebView2Find::Stop` does for us.
    fn stop_find_sessions(&mut self) {
        self.find_generation = self.find_generation.wrapping_add(1);
        for (_, session) in self.find.drain(..) {
            session.close();
        }
    }
    fn close_find(&mut self, notify: bool) {
        self.stop_find_sessions();
        self.find_target = None;
        let was_open = self.find_open.replace(false);
        if notify && was_open {
            self.emit(json!({"type":"findClosed"}));
        }
    }
    fn find_page(&self, id: &str) -> Option<&Page> {
        self.peek.as_ref().filter(|peek| peek.tab.id == id).map(|peek| &peek.page)
            .or_else(|| self.pages.get(id))
            .filter(|page| model::is_web(&page.url))
    }
    fn split_find_ids(&self) -> Option<[String; 2]> {
        if self.peek.is_some() || self.fullscreen_page.is_some() || self.reader.is_some() {
            return None;
        }
        let [left, right] = self.state.split_find_tabs()?;
        self.find_page(&left.id)?;
        self.find_page(&right.id)?;
        Some([left.id.clone(), right.id.clone()])
    }
    fn focused_find_id(&self) -> String {
        if let Some((id, _)) = &self.fullscreen_page { return id.clone(); }
        if let Some(peek) = &self.peek { return peek.tab.id.clone(); }
        if let Some(right) = self.state.active().and_then(|tab| tab.split_with.as_ref()) {
            let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            if self.find_page(right).is_some_and(|page| unsafe {
                let hwnd = page.view.hwnd();
                GetGUIThreadInfo(0, &mut info).is_ok()
                    && (hwnd == info.hwndFocus || IsChild(hwnd, info.hwndFocus).as_bool())
            }) {
                return right.clone();
            }
        }
        self.state.active_tab.clone()
    }
    /// Opens with single-page scope. Re-focusing the existing bar does not
    /// lose its original pane when the popup now owns keyboard focus.
    fn open_find(&mut self) {
        if self.find_open.get() {
            if let Some(popup) = &self.popup { let _ = popup.focus(); }
            self.emit(json!({"type":"findFocus"}));
            return;
        }
        let target = self.focused_find_id();
        if self.find_page(&target).is_none() { return; }
        let can_find_both = self.split_find_ids().is_some();
        self.find_target = Some(target);
        if let Some(popup) = &self.popup { let _ = popup.focus(); }
        self.find_open.set(true);
        self.emit(json!({"type":"findOpen","canFindBoth":can_find_both}));
    }
    /// Start both independent native sessions after stopping the old ones.
    /// Queued callbacks from a previous query or scope carry an old generation.
    fn start_find(&mut self, query: &str, both: bool) {
        if !self.find_open.get() { return; }
        self.stop_find_sessions();
        let query: String = query.trim().chars().take(crate::find::MAX_QUERY_CHARS).collect();
        if query.is_empty() { return; }
        let targets = if both {
            self.split_find_ids().map(|[left, right]| vec![
                (Some(model::FindPane::Left), left), (Some(model::FindPane::Right), right),
            ])
        } else {
            self.find_target.clone().map(|id| vec![(None, id)])
        };
        let Some(targets) = targets else { self.close_find(true); return; };
        for (pane, id) in targets {
            let proxy = self.proxy.clone();
            let generation = self.find_generation;
            let report: crate::find::Report = Rc::new(move |count, active| {
                let _ = proxy.send_event(Event::FindMatches(generation, pane, count, active));
            });
            let started = match self.find_page(&id) {
                Some(page) => crate::find::start(&page.view, &query, id, page.url.clone(), report),
                None => Err("当前页面不支持页内查找".into()),
            };
            match started {
                Ok(session) => self.find.push((pane, session)),
                Err(message) => {
                    self.error(message);
                    self.close_find(true);
                    break;
                }
            }
        }
    }
    /// A saved site zoom takes precedence over the accessibility preference.
    fn site_zoom_for(&self, url: &str) -> f64 {
        if !model::is_web(url) {
            return 1.0;
        }
        model::site_key(url)
            .and_then(|site| self.state.site_zoom.get(&site).copied())
            .filter(|factor| model::valid_zoom(*factor))
            .unwrap_or(self.state.settings.default_page_zoom)
    }
    fn apply_default_page_zoom(&self) {
        let pages = self.state.tabs.iter().filter_map(|tab| {
            let page = self.reader.as_ref().filter(|reader| reader.id == tab.id)
                .map(|reader| &reader.original)
                .or_else(|| self.pages.get(&tab.id))?;
            Some((tab, page))
        });
        for (tab, page) in pages.chain(self.peek.iter().map(|peek| (&peek.tab, &peek.page))) {
            if model::is_web(&tab.url) && tab.zoom.is_none() {
                page.restore_zoom(self.site_zoom_for(&tab.url));
            }
        }
        self.emit_active_zoom();
    }
    /// Tells the UI the shown page's zoom, so its site menu and toast start in
    /// the right place after a tab, space or split switch.
    fn emit_active_zoom(&self) {
        let factor = self.page().and_then(|view| crate::site::zoom_factor(view).ok()).unwrap_or(1.0);
        self.emit(json!({"type":"zoom","factor":factor}));
    }
    fn page_zoom_changed(&mut self, id: &str, hwnd: isize, factor: f64) {
        if !model::valid_zoom(factor) {
            return;
        }
        let (tab, page, in_peek) = if let Some(peek) = self.peek.as_mut().filter(|peek| peek.tab.id == id) {
            (&mut peek.tab, &peek.page, true)
        } else {
            let Some(page) = self.pages.get(id) else { return };
            let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.id == id) else { return };
            (tab, page, false)
        };
        let previous = page.zoom_default.get();
        // Navigation can also emit ZoomFactorChanged. Load restores the saved
        // factor first. Discard notifications superseded by that restore or an input.
        if page.view.hwnd().0 as isize != hwnd
            || !page.visible.get()
            || (previous - factor).abs() <= 0.001
            || !crate::site::zoom_factor(&page.view)
                .is_ok_and(|current| (current - factor).abs() <= 0.001)
        {
            return;
        }
        let factor = factor.clamp(model::ZOOM_STEPS[0], *model::ZOOM_STEPS.last().unwrap());
        // Setting the factor makes it the controller's default across navigations.
        if page.set_zoom(factor).is_err() || (previous - factor).abs() <= 0.001 {
            return;
        }
        tab.zoom = Some(factor);
        if !in_peek {
            self.save();
            self.publish();
        }
        if in_peek || (self.peek.is_none() && self.state.active_tab == id) {
            self.emit(json!({"type":"zoom","factor":factor}));
        }
        self.emit(json!({"type":"zoomNotice","id":id,"factor":factor}));
    }
    /// A short-lived message for the floating layer. `action` names the button
    /// ("undoBatch" for the batch Undo), or is absent for a plain notice.
    fn toast(&self, message: &str, action: Option<&str>) {
        self.emit(json!({"type":"toast","message":message,"action":action}));
    }
    fn focus_page_or_ui(&self) {
        if let Some(page) = self.page() {
            let _ = page.focus();
        } else if let Some(ui) = &self.ui {
            let _ = ui.focus();
        }
    }
    fn register_page_menu(&self, view: &WebView) {
        let proxy = self.proxy.clone();
        let settings = self.live_settings.clone();
        // Older runtimes can continue to present their built-in menu.
        let _ = crate::page_menu::register(
            view,
            self.page_menu_inbox.clone(),
            move || settings.borrow().read_aloud_enabled,
            move || proxy.send_event(Event::PageMenuRequested).is_ok(),
        );
    }
    fn page_menu_page(&self, source: HWND) -> Option<(&str, &Page)> {
        if let Some(peek) = &self.peek {
            return (peek.shown.get() && peek.page.view.hwnd() == source).then_some((&peek.tab.id, &peek.page));
        }
        self.pages.iter().find_map(|(id, page)| {
            (page.view.hwnd() == source && page.visible.get() && self.state.visible_tab(id))
                .then_some((id.as_str(), page))
        })
    }
    fn page_menu_source(&self, source: HWND) -> Option<&WebView> {
        self.page_menu_page(source).map(|(_, page)| &page.view)
    }
    fn show_page_menu(&mut self) {
        let Some(mut request) = self.page_menu_inbox.take() else { return };
        if self.quit_pending || self.overlay || self.tab_switching.get() || self.extension_popup.is_some()
            || self.page_menu_source(request.source).is_none()
        {
            return;
        }
        if !self.popup_ready || self.raise_fullscreen_surface(true).is_err() {
            request.use_default();
            return;
        }
        let (Some(popup), Some(window)) = (&self.popup, &self.window) else { return };
        self.page_menu_ticket += 1;
        let anchor = request.anchor(popup.hwnd(), window.scale_factor());
        if self.page_menu_page(request.source).is_some_and(|(id, _)| {
            self.read_aloud_page(id, request.source.0 as isize).is_some()
        }) {
            request.allow_read_aloud();
        }
        request.allow_link_actions();
        if self.screenshot_page(request.source).is_some() {
            request.allow_screenshots();
        }
        self.emit(json!({"type":"pageContextMenu", "pageMenu": {
            "ticket":self.page_menu_ticket, "anchor":anchor, "items":request.items,
            "fullscreen":self.fullscreen_page.is_some(),
        }}));
        self.page_menu = Some(request);
    }
    fn close_page_menu(&mut self) {
        if self.page_menu.take().is_some() {
            let _ = self.raise_fullscreen_surface(false);
            self.emit(json!({"type":"pageContextMenu", "pageMenu":null, "ticket":self.page_menu_ticket}));
        }
    }
    fn raise_fullscreen_surface(&self, menu_open: bool) -> windows::core::Result<()> {
        let Some((id, hwnd)) = &self.fullscreen_page else { return Ok(()) };
        let use_popup = menu_open || self.screenshot_card.as_ref().is_some_and(|card| card.visible);
        let view = if use_popup { self.popup.as_ref() } else { self.page_with_handle(id, *hwnd).map(|page| &page.view) };
        if let Some(view) = view {
            unsafe { SetWindowPos(view.hwnd(), Some(HWND_TOP), 0, 0, 0, 0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?; }
        }
        Ok(())
    }
    fn complete_page_menu(&mut self, ticket: u64, command: Option<i32>) {
        if ticket != self.page_menu_ticket { return; }
        let Some(mut request) = self.page_menu.take() else { return };
        let _ = self.raise_fullscreen_surface(false);
        let mut read_aloud = None;
        let mut screenshot = None;
        let mut navigation = None;
        if let Some((id, page)) = self.page_menu_page(request.source) {
            let _ = page.view.focus();
            if command == Some(crate::page_menu::READ_ALOUD_SELECTION) {
                read_aloud = request.take_read_aloud_selection().map(|text| (id.to_owned(), request.source.0 as isize, text));
            } else if let Some(command) = command {
                // Peek handles navigation without a tab ID. Split panes need the source ID.
                let tab = self.peek.is_none().then_some(id);
                if let Some(action) = request.take_link_command(command, tab) {
                    navigation = Some(action);
                } else if let Some(copy) = request.screenshot_action(command) {
                    screenshot = Some((request.source, copy));
                } else {
                    request.select(command);
                }
            }
            self.page_menu_focus = Some(request.source);
        }
        drop(request);
        self.emit(json!({"type":"pageContextMenu", "pageMenu":null, "ticket":ticket}));
        if let Some(action) = navigation {
            self.command(action, None);
        }
        if let Some((id, hwnd, text)) = read_aloud {
            self.start_read_aloud(id, hwnd, Some(text));
        }
        if let Some((source, copy)) = screenshot {
            self.start_screenshot(Some(source), copy);
        }
    }
    fn capture_context_menu_backdrop(&self, ticket: u64) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let full = Rect { width: size.width, height: size.height, ..Rect::default() };
        let capture = |view: &WebView, layer, rect| {
            let proxy = self.proxy.clone();
            let _ = self.thumbnail_encoder.capture(view, None, move |image| {
                if let Some(image) = image {
                    let _ = proxy.send_event(Event::ContextMenuBackdrop(ticket, layer, rect, image));
                }
            });
        };
        if let Some((id, hwnd)) = &self.fullscreen_page {
            if let Some(page) = self.page_with_handle(id, *hwnd) { capture(&page.view, 0, full); }
            return;
        }
        if let Some(ui) = &self.ui { capture(ui, 0, full); }
        if let Some(tab) = self.state.active() {
            let panes = std::iter::once((&tab.id, self.primary)).chain(tab.split_with.as_ref().zip(self.secondary));
            for (index, (id, rect)) in panes.enumerate() {
                if let Some(page) = self.pages.get(id).filter(|page| page.visible.get()) {
                    capture(&page.view, index + 1, rect);
                }
            }
        }
        if let Some(peek) = &self.peek {
            if let Some(rect) = peek.rect.filter(|_| peek.shown.get()) { capture(&peek.page.view, 3, rect); }
        }
    }
    fn track_webview_focus(&self, view: &WebView) -> windows::core::Result<()> {
        let last_focused = self.last_focused_view.clone();
        let hwnd = view.hwnd();
        let got_focus = FocusChangedEventHandler::create(Box::new(move |_, _| {
            last_focused.set(hwnd);
            Ok(())
        }));
        let proxy = self.proxy.clone();
        let modifier = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut key = 0;
                unsafe { args.VirtualKey(&mut key)?; }
                if key == u32::from(VK_CONTROL.0) || key == u32::from(VK_LCONTROL.0)
                    || key == u32::from(VK_RCONTROL.0)
                {
                    // Observe Ctrl without handling it or changing shortcut delivery.
                    let _ = proxy.send_event(Event::WorkspaceHintInput);
                }
            }
            Ok(())
        }));
        unsafe {
            let controller = view.controller();
            controller.add_GotFocus(&got_focus, &mut 0)?;
            controller.add_AcceleratorKeyPressed(&modifier, &mut 0)
        }
    }
    fn restore_keyboard_focus(&self) {
        let Some(handle) = self.window.as_ref().and_then(|window| window.window_handle().ok()) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let mut state = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // Query the foreground input queue so focus in WebView2's renderer
        // window is also visible here, even when it belongs to another thread.
        unsafe {
            if GetGUIThreadInfo(0, &mut state).is_err() || state.hwndActive != hwnd
                || (IsChild(hwnd, state.hwndFocus).as_bool() && IsWindowVisible(state.hwndFocus).as_bool())
            {
                return;
            }
        }
        let visible = |view: &&WebView| unsafe { IsWindowVisible(view.hwnd()).as_bool() };
        let page = self.page().filter(visible);
        let last = self.last_focused_view.get();
        let previous = self.ui.iter()
            .chain(self.popup.iter().filter(|_| self.popup_has_regions))
            .chain(self.peek.iter().map(|peek| &peek.page.view))
            .chain(self.pages.values().map(|page| &page.view))
            .find(|view| view.hwnd() == last && visible(view));
        let target = if self.fullscreen_page.is_some() { page } else { previous.or(page) };
        if let Some(view) = target.or(self.ui.as_ref()) {
            let _ = view.focus();
        }
    }
    /// Closes a set of tabs as one undoable batch, keeping enough geometry to put
    /// them back exactly where they were. Used by Clear, Close Others and Close Below.
    fn close_batch(&mut self, ids: Vec<String>, faded: bool) {
        if ids.is_empty() {
            return;
        }
        let before: std::collections::HashSet<String> =
            self.state.tabs.iter().map(|tab| tab.id.clone()).collect();
        let previous_active = self.state.active_tab.clone();
        let mut entries = Vec::new();
        for id in ids {
            if let Some(index) = self.state.tabs.iter().position(|tab| tab.id == id) {
                let tab = self.state.tabs[index].clone();
                if tab.bookmark_id.is_some() {
                    continue;
                }
                entries.push((tab.space_id.clone(), index, tab));
            }
        }
        if entries.is_empty() {
            return;
        }
        let count = entries.len();
        self.state.close_many(entries.iter().map(|(_, _, tab)| tab.id.as_str()));
        for (_, _, tab) in &entries {
            self.playing.remove(&tab.id);
        }
        let auto_created = self
            .state
            .tabs
            .iter()
            .find(|tab| !before.contains(&tab.id))
            .map(|tab| tab.id.clone());
        self.undo_batch = Some(UndoBatch {
            entries,
            previous_active,
            auto_created,
        });
        self.publish();
        self.save();
        if let Err(error) = self.sync() {
            self.error(error);
        }
        self.focus_page_or_ui();
        self.toast(
            &format!("已关闭 {count} 个{}标签", if faded { "旧" } else { "" }),
            Some("undoBatch"),
        );
    }
    /// Puts the last batch back at its original indexes and restores selection.
    fn undo_batch(&mut self) {
        let Some(batch) = self.undo_batch.take() else {
            return;
        };
        let count = batch.entries.len();
        if let Some(blank) = batch.auto_created {
            self.state.tabs.retain(|tab| tab.id != blank);
        }
        let mut entries = batch.entries;
        entries.sort_by_key(|(_, index, _)| *index);
        let mut restored = Vec::new();
        for (space_id, index, mut tab) in entries {
            if self.state.tabs.iter().any(|existing| existing.id == tab.id) {
                continue;
            }
            tab.space_id = if self.state.spaces.iter().any(|space| space.id == space_id) {
                space_id
            } else {
                self.state.active_space.clone()
            };
            tab.last_activated = model::now_secs();
            let position = index.min(self.state.tabs.len());
            restored.push(tab.id.clone());
            self.state.tabs.insert(position, tab);
        }
        let target = self
            .state
            .tabs
            .iter()
            .any(|tab| tab.id == batch.previous_active)
            .then_some(batch.previous_active)
            .or_else(|| restored.first().cloned());
        if let Some(id) = target {
            self.state.activate(&id);
        }
        // Undo re-adds the tabs itself, so the closed stack must not offer them again.
        self.state.closed.retain(|tab| !restored.contains(&tab.id));
        self.publish();
        self.save();
        if let Err(error) = self.sync() {
            self.error(error);
        }
        self.focus_page_or_ui();
        self.toast(&format!("已恢复 {count} 个标签"), None);
    }
    fn publish_downloads(&self, refresh_files: bool) {
        self.download_sources.borrow_mut()
            .retain(|id, _| self.download_ops.borrow().contains_key(id));
        let items = self.downloads.borrow().items.clone();
        self.emit(json!({"type": "downloads", "items": items}));
        if refresh_files {
            self.check_download_files();
        }
    }
    fn check_download_files(&self) {
        // Bound disk work even if an old path points at an offline share.
        if self.checking_files.get() {
            self.recheck_files.set(true);
            return;
        }
        let checks = self.downloads.borrow().file_checks();
        if checks.is_empty() { return; }
        self.checking_files.set(true);
        let proxy = self.proxy.clone();
        if let Err(error) = std::thread::Builder::new().name("rove-download-files".into()).spawn(move || {
            let results = checks.into_iter().map(|(id, path)| {
                let exists = std::path::Path::new(&path).is_file();
                (id, path, exists)
            }).collect();
            let _ = proxy.send_event(Event::DownloadFilesChecked(results));
        }) {
            self.checking_files.set(false);
            eprintln!("Rove download file check: {error}");
        }
    }
    fn save_downloads(&mut self) {
        let items = self.downloads.borrow().items.clone();
        if let Err(error) = self.storage.save_downloads(&items) {
            self.error(error);
        }
    }
    fn clear_finished_downloads(&mut self, discard_partials: bool) -> rusqlite::Result<()> {
        let mut next = Downloads { items: self.downloads.borrow().items.clone() };
        let removed = next.clear_clearable();
        if removed.is_empty() {
            return Ok(());
        }
        self.storage.save_downloads(&next.items)?;
        *self.downloads.borrow_mut() = next;
        if discard_partials {
            for item in &removed {
                self.discard_partial(item);
            }
        }
        self.download_ops
            .borrow_mut()
            .retain(|id, _| self.downloads.borrow().get(id).is_some());
        self.publish_downloads(true);
        Ok(())
    }
    fn clear_browsing_data(
        &mut self,
        kinds: impl IntoIterator<Item = BrowsingDataKind>,
        request_id: Option<String>,
    ) {
        let mut pending = VecDeque::new();
        for kind in kinds {
            if !pending.contains(&kind) {
                pending.push_back(kind);
            }
        }
        if pending.is_empty() {
            return;
        }
        if self.data_clear.is_some() {
            for kind in pending {
                self.emit_data_cleared(request_id.as_deref(), kind, false);
            }
            return;
        }
        self.data_clear = Some(BrowsingDataClear { request_id, pending, view: None });
        self.clear_next_browsing_data();
    }

    fn clear_next_browsing_data(&mut self) {
        while let Some(kind) = self.data_clear.as_mut().and_then(|clear| clear.pending.pop_front()) {
            let result = match kind {
                BrowsingDataKind::History => {
                    // Update recently closed before quit can save the session again.
                    self.state.closed.clear();
                    self.save();
                    self.publish();
                    let proxy = self.proxy.clone();
                    self.session_writer.clear_history(move |ok| {
                        let _ = proxy.send_event(Event::HistoryCleared(ok));
                    });
                    return;
                }
                BrowsingDataKind::Downloads => self.clear_finished_downloads(false).map_err(Into::into),
                BrowsingDataKind::Cache | BrowsingDataKind::SiteData => match self.clear_web_browsing_data(kind) {
                    Ok(view) => {
                        self.data_clear.as_mut().unwrap().view = Some((kind, view));
                        return;
                    }
                    Err(error) => Err(error),
                },
            };
            self.report_data_clear(kind, result.is_ok());
            if let Err(error) = result {
                eprintln!("Rove clear {kind:?}: {error}");
            }
        }
        self.data_clear = None;
    }

    fn clear_web_browsing_data(&mut self, kind: BrowsingDataKind) -> Result<WebView, Box<dyn std::error::Error>> {
        let view = browsing_webview(&mut self.context, self.web_environment.clone(), self.web_args.clone(), self.font_fingerprint_protection)
            .with_url("about:blank")
            .with_visible(false)
            .with_focused(false)
            .build_as_child(self.window.as_ref().ok_or("窗口尚未就绪")?)?;
        self.remember_web_environment(&view)?;
        let proxy = self.proxy.clone();
        let hwnd = view.hwnd().0 as isize;
        web_settings::clear(&view, kind, move |ok| {
            let _ = proxy.send_event(Event::DataCleared(kind, hwnd, ok));
        })?;
        Ok(view)
    }

    fn emit_data_cleared(&self, request_id: Option<&str>, kind: BrowsingDataKind, ok: bool) {
        let message = match (kind, ok) {
            (_, false) => "清除失败，请重试",
            (BrowsingDataKind::History, true) => "已清除浏览历史",
            _ => "已清除浏览数据",
        };
        self.emit(json!({"type":"dataCleared", "requestId":request_id, "action":kind, "ok":ok, "message":message}));
    }

    fn report_data_clear(&self, kind: BrowsingDataKind, ok: bool) {
        let request_id = self.data_clear.as_ref().and_then(|clear| clear.request_id.as_deref());
        self.emit_data_cleared(request_id, kind, ok);
    }

    fn refresh_downloads(&mut self) {
        // COM calls can dispatch callbacks. Never hold a RefCell borrow while
        // querying an operation or releasing its last reference.
        let operations: Vec<_> = self.download_ops.borrow().iter()
            .map(|(id, operation)| (id.clone(), operation.clone()))
            .collect();
        let mut persist = false;
        for (id, operation) in operations {
            if let Ok(changed) = sync_download(&operation, &id, &self.downloads, &self.download_ops) {
                persist |= changed;
            }
        }
        if persist {
            self.save_downloads();
        }
        self.publish_downloads(persist);
    }
    /// A cancelled or failed download leaves a partial file; Zigzag discards it
    /// when the row goes, so Clear never leaves hidden debris behind.
    fn discard_partial(&self, item: &DownloadItem) {
        if matches!(item.state, DownloadState::Failed | DownloadState::Cancelled) {
            let path = std::path::Path::new(&item.path);
            if path.is_file() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    fn open_path(&self, path: &std::path::Path) {
        use windows::core::w;
        let file = HSTRING::from(path.as_os_str());
        unsafe { ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL) };
    }
    fn reveal_path(&self, path: &std::path::Path) {
        use windows::core::w;
        let explorer = HSTRING::from("explorer.exe");
        let arguments = HSTRING::from(format!("/select,\"{}\"", path.display()));
        unsafe { ShellExecuteW(None, w!("open"), &explorer, &arguments, None, SW_SHOWNORMAL) };
    }
    fn download_folder(&self) -> PathBuf {
        if !self.state.settings.download_folder.is_empty() {
            return PathBuf::from(&self.state.settings.download_folder);
        }
        directories::UserDirs::new()
            .and_then(|dirs| dirs.download_dir().map(|path| path.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    }
    fn review_download(&mut self, id: String) {
        if self.download_popup_visible {
            // Let the history panel release focus before opening the native dialog.
            self.pending_download_review = Some(id);
            return;
        }
        let source = self.download_sources.borrow().get(&id).cloned();
        let Some(source) = source else {
            self.error("这个下载已结束");
            return;
        };
        if self.pages.contains_key(&source) {
            self.state.activate(&source);
            self.publish();
            self.save();
            if let Err(error) = self.sync() {
                self.error(error);
                return;
            }
        }
        let view = self.pages.get(&source).map(|page| &page.view)
            .or_else(|| self.peek.as_ref().filter(|peek| peek.tab.id == source).map(|peek| &peek.page.view))
            .or_else(|| self.page());
        let Some(view) = view else {
            self.error("下载来源页面已关闭");
            return;
        };
        let _ = view.focus();
        if let Err(error) = unsafe {
            view.webview().cast::<ICoreWebView2_9>().and_then(|view| view.OpenDefaultDownloadDialog())
        } {
            self.error(format!("无法显示下载提示：{error}"));
        }
    }
    fn download_action(&mut self, id: Option<String>, action: &str) {
        if action == "openFolder" {
            let folder = self.download_folder();
            if !folder.is_dir() {
                self.error("下载文件夹不存在");
                return;
            }
            self.open_path(&folder);
            return;
        }
        if action == "clearFinished" {
            if let Err(error) = self.clear_finished_downloads(true) {
                self.error(error);
            }
            return;
        }
        let Some(id) = id else { return };
        let operation = self.download_ops.borrow().get(&id).cloned();
        match action {
            "review" => self.review_download(id),
            "pause" => {
                if let Some(operation) = &operation {
                    if let Err(error) = unsafe { operation.Pause() } {
                        self.error(format!("无法暂停下载：{error}"));
                        return;
                    }
                }
                if let Some(item) = self.downloads.borrow_mut().get_mut(&id)
                    .filter(|item| item.is_active())
                {
                    item.state = DownloadState::Paused;
                }
                self.save_downloads();
                self.publish_downloads(true);
            }
            "resume" => {
                let Some(operation) = operation else {
                    self.error("这个下载已经无法继续");
                    return;
                };
                let mut can_resume = BOOL::default();
                let resumable = unsafe { operation.CanResume(&mut can_resume) }.is_ok()
                    && can_resume.as_bool();
                if !resumable {
                    self.error("这个下载已经无法继续");
                    return;
                }
                if let Err(error) = unsafe { operation.Resume() } {
                    self.error(format!("无法继续下载：{error}"));
                    return;
                }
                if let Some(item) = self.downloads.borrow_mut().get_mut(&id)
                    .filter(|item| item.is_active())
                {
                    item.state = DownloadState::InProgress;
                }
                self.save_downloads();
                self.publish_downloads(true);
            }
            "cancel" => {
                if let Some(operation) = &operation {
                    let _ = unsafe { operation.Cancel() };
                }
                let active = self.downloads.borrow().get(&id).is_some_and(DownloadItem::is_active);
                if active {
                    self.downloads
                        .borrow_mut()
                        .finish(&id, DownloadState::Cancelled, None);
                }
                self.download_ops.borrow_mut().remove(&id);
                self.save_downloads();
                self.publish_downloads(true);
            }
            "remove" => {
                if let Some(item) = self.downloads.borrow_mut().remove(&id) {
                    self.discard_partial(&item);
                }
                self.download_ops.borrow_mut().remove(&id);
                self.save_downloads();
                self.publish_downloads(true);
            }
            "open" | "reveal" => {
                let Some(item) = self.downloads.borrow().get(&id)
                    .filter(|item| item.state == DownloadState::Finished).cloned()
                else {
                    return;
                };
                let path = PathBuf::from(&item.path);
                if !path.is_file() {
                    self.error("文件已被移动或删除");
                    return;
                }
                if action == "open" {
                    self.open_path(&path);
                } else {
                    self.reveal_path(&path);
                }
            }
            _ => {}
        }
    }
    fn remember_web_environment(&mut self, view: &WebView) -> windows::core::Result<()> {
        crate::inprivate::verify(view)?;
        self.web_environment.get_or_insert_with(|| view.environment());
        if let Err(error) = self.web_recovery.watch(view, self.proxy.clone()) {
            eprintln!("Rove WebView2 process monitor: {error}");
        }
        if web_settings::set_tracking_protection(view, self.state.settings.tracking_protection).is_err() {
            self.error("无法应用跟踪防护等级，请重试。");
        }
        Ok(())
    }

    fn update_tracking_protection(&self) -> windows::core::Result<()> {
        // A profile handle can become invalid after the last browsing WebView closes.
        let view = self.pages.values().next().map(|page| &page.view)
            .or_else(|| self.peek.as_ref().map(|peek| &peek.page.view))
            .or_else(|| self.preview_renders.values().next().map(|preview| &preview.view))
            .or_else(|| self.extension_view.as_ref().map(|extension| &extension.view))
            .or_else(|| self.data_clear.as_ref()?.view.as_ref().map(|(_, view)| view));
        let Some(view) = view else {
            // The next browsing WebView applies the saved choice when it opens.
            return Ok(());
        };
        web_settings::set_tracking_protection(view, self.state.settings.tracking_protection)
    }

    fn build_page(&mut self, tab: &Tab) -> Result<Page, Box<dyn std::error::Error>> {
        self.build_browsing_page(tab, false)
    }

    fn build_browsing_page(&mut self, tab: &Tab, web_popup: bool) -> Result<Page, Box<dyn std::error::Error>> {
        let navigation = Rc::new(NavigationPolicy {
            external_document: Default::default(),
            bookmarked: Cell::new(tab.bookmark_id.is_some()),
            current: RefCell::new(tab.url.clone()),
            host_navigation: Cell::new(false),
        });
        let extension_id = url::Url::parse(&tab.url).ok()
            .as_ref().and_then(model::extension_id).map(str::to_owned);
        let view = browsing_webview(&mut self.context, self.web_environment.clone(), self.web_args.clone(), self.font_fingerprint_protection)
            .with_visible(false)
            .with_focused(false)
            .with_background_color(surface_color(self.state.theme == "dark"))
            .with_theme(if self.state.theme == "dark" {
                wry::Theme::Dark
            } else {
                wry::Theme::Light
            })
            .with_navigation_handler(move |url| {
                model::is_web(&url) || url == "about:blank" || model::is_local_file(&url)
                    || extension_id.as_deref().is_some_and(|id| {
                        url::Url::parse(&url).is_ok_and(|url| model::extension_id(&url) == Some(id))
                    })
            })
            .with_initialization_script(include_str!("peek-links.js"))
            .with_initialization_script(include_str!("chrome-store-install.js"))
            .with_initialization_script_for_main_only(include_str!("now-playing-session.js"), false)
            // Keep native forward navigation and a fallback for gestures the page cannot claim.
            .with_initialization_script(crate::page_motion::SCRIPT)
            .with_back_forward_navigation_gestures(true)
            // The page adapters use standard window requests. Websites have no application IPC.
            .build_as_child(self.window.as_ref().unwrap())?;
        self.remember_web_environment(&view)?;
        self.track_webview_focus(&view)?;
        self.register_page_menu(&view);
        // Wry's zoom option also enables pinch, which is handled separately by WebView2.
        unsafe { view.webview().Settings()?.SetIsZoomControlEnabled(true)?; }
        crate::web_settings::apply(&view, &self.state.settings)?;
        let shared = PageShared {
            web_popup_inbox: self.web_popup_inbox.clone(),
            peek_visible: self.peek_visible.clone(),
            find_open: self.find_open.clone(),
            downloads_open: self.downloads_open.clone(),
            tab_switching: self.tab_switching.clone(),
            downloads: self.downloads.clone(),
            download_ops: self.download_ops.clone(),
            download_sources: self.download_sources.clone(),
            save_path: Default::default(),
        };
        let save_path = shared.save_path.clone();
        register_page_events(
            &view,
            tab.id.clone(),
            self.proxy.clone(),
            shared,
            navigation.clone(),
            self.live_settings.clone(),
        )?;
        let error_page = crate::error_page::install(&view, self.state.theme == "dark", &self.state.settings.language)?;
        let renderer = Rc::new(recovery::Renderer::default());
        register_page_loading(&view, tab.id.clone(), self.proxy.clone(), renderer.clone())?;
        let _ = crate::site::set_muted(&view, tab.muted);
        let permission_document = Rc::new(permissions::Document::default());
        let proxy = self.proxy.clone();
        permissions::register(&view, tab.id.clone(), &permission_document, self.permissions.inbox.clone(), move || {
            let _ = proxy.send_event(Event::PermissionsChanged);
        })?;
        let media = Rc::new(crate::site::MediaPlayback::default());
        media.install(&view)?;
        let page = Page {
            permission_document,
            agent_frames: Rc::default(),
            media,
            resize_surface: Rc::new(crate::resize_surface::Surface::new(view.hwnd(), Some(view.webview()), self.resize_appearance)),
            view,
            save_path,
            url: tab.url.clone(),
            clip: Rc::new(WindowClip::page(self.state.theme == "dark")),
            thumbnail_version: 0,
            thumbnail_attempt: None,
            visible: Cell::new(false),
            bounds: Rc::new(Cell::new(None)),
            viewport: Rc::new(Cell::new(None)),
            dark: Cell::new(self.state.theme == "dark"),
            transparent: false,
            zoom_default: Cell::new(1.0),
            navigation,
            error_page,
            renderer,
            sleeping: Rc::new(Cell::new(false)),
            sleep_pending: Rc::new(Cell::new(false)),
            sleep_failed_at: Cell::new(None),
        };
        page.restore_zoom(tab.zoom.unwrap_or_else(|| self.site_zoom_for(&tab.url)));
        // WebView2 requires an un-navigated child to preserve WindowProxy, the
        // opener and subsequent JS location changes. The engine starts the load.
        if !web_popup {
            page.navigation.host_navigation.set(model::is_local_file(&tab.url));
            page.load_url(&tab.url, false)?;
        }
        Ok(page)
    }

    fn open_web_popup(&mut self, request: WebPopupRequest) -> Result<(), Box<dyn std::error::Error>> {
        if self.quit_pending || self.window.is_none() { return Ok(()); }
        let Some(navigation) = request.navigation.upgrade() else { return Ok(()); };
        if navigation.external_document.generation() != request.generation { return Ok(()); }

        // Peek has a temporary controller. Preserve its previous link behavior
        // rather than giving a regular tab an opener that Peek may destroy.
        if self.peek.as_ref().is_some_and(|peek| {
            peek.tab.id == request.source && Rc::ptr_eq(&peek.page.navigation, &navigation)
        }) {
            let url = request.url.clone();
            drop(request);
            if model::is_web(&url) {
                self.command(Command::OpenAfter { id: self.state.active_tab.clone(), url }, None);
            }
            return Ok(());
        }
        if !self.state.visible_tab(&request.source)
            || !self.pages.get(&request.source).is_some_and(|p| Rc::ptr_eq(&p.navigation, &navigation))
        {
            return Ok(());
        }

        let mut next = self.state.clone();
        next.open_web_popup(&request.source, request.url.clone())?;
        let tab = next.active().ok_or("Missing popup tab")?.clone();
        let page = self.build_browsing_page(&tab, true)?;
        if navigation.external_document.generation() != request.generation {
            return Ok(());
        }
        unsafe { request.args.SetNewWindow(&page.view.webview())?; }
        self.close_find(true);
        self.close_extension_menu();
        self.state = next;
        self.pages.insert(tab.id, page);
        drop(request);
        self.save();
        self.publish();
        self.sync()
    }
    fn invalidate_thumbnail(&mut self, id: &str) {
        if self.tab_captures.cancel(id) { self.schedule_tab_capture(); }
        if let Some(page) = self.pages.get_mut(id) {
            page.thumbnail_version += 1;
            page.thumbnail_attempt = None;
        }
        self.thumbnails.remove(id);
        self.emit(json!({"type":"thumbnail","id":id,"image":null,"kept":self.thumbnails.ids()}));
    }
    fn publish_thumbnail(&mut self, id: String, url: String, image: String, fully_loaded: bool) {
        if self.thumbnails.insert(id.clone(), url, image, fully_loaded) {
            self.emit(json!({
                "type": "thumbnail", "id": id,
                "image": self.thumbnails.image(&id), "kept": self.thumbnails.ids(),
            }));
        }
    }
    fn refresh_visible_thumbnails(&mut self) {
        let ids = [
            Some(self.state.active_tab.clone()),
            self.state.active().and_then(|t| t.split_with.clone()),
        ];
        for id in ids.into_iter().flatten() {
            if let Some(page) = self.pages.get_mut(&id).filter(|_| !self.tab_captures.contains(&id)) {
                page.thumbnail_version += 1;
                page.thumbnail_attempt = None;
            }
        }
        self.pump_thumbnails();
    }

    /// Saved groups may be partially unloaded. Looking at one must never create a page.
    fn preview_tabs(&self, id: &str) -> Option<Vec<String>> {
        if self.overlay || self.peek.is_some() || (self.state.sidebar_collapsed && !self.state.settings.horizontal_tabs) {
            return None;
        }
        let mut tabs = if let Some(mark) = self.state.bookmark(id) {
            if mark
                .space_id
                .as_ref()
                .is_some_and(|space| space != &self.state.active_space)
            {
                return None;
            }
            self.state
                .tabs
                .iter()
                .filter(|t| {
                    t.bookmark_id
                        .as_ref()
                        .is_some_and(|key| key == id || Some(key) == mark.split_with.as_ref())
                })
                .map(|t| t.id.clone())
                .collect::<Vec<_>>()
        } else {
            let tab = self
                .state
                .tabs
                .iter()
                .find(|t| t.id == id && t.space_id == self.state.active_space)?;
            self.state
                .tabs
                .iter()
                .filter(|t| {
                    t.id == tab.id
                        || Some(&t.id) == tab.split_with.as_ref()
                        || t.split_with.as_ref() == Some(&tab.id)
                })
                .map(|t| t.id.clone())
                .collect()
        };
        if tabs.len() == 1 {
            let first = self.state.tabs.iter().find(|t| t.id == tabs[0]).unwrap();
            if let Some(partner) = self.state.tabs.iter().find(|t| {
                Some(&t.id) == first.split_with.as_ref() || t.split_with.as_ref() == Some(&first.id)
            }) {
                tabs.push(partner.id.clone());
            }
        }
        if tabs.iter().any(|id| {
            id == &self.state.active_tab
                || self.state.active().and_then(|t| t.split_with.as_ref()) == Some(id)
        }) {
            return None;
        }
        Some(tabs)
    }

    fn ensure_preview_renders(&mut self, id: &str) -> Result<(), Box<dyn std::error::Error>> {
        let targets = crate::preview::targets(&self.state, id).unwrap_or_default();
        self.preview_renders.retain(|key, p| targets.iter().any(|t| &t.id == key && t.url == p.source));
        self.preview_captures.retain(|id| self.preview_renders.contains_key(id));
        for tab in targets {
            if !model::is_web(&tab.url) || self.pages.contains_key(&tab.id) || self.preview_renders.contains_key(&tab.id) || self.thumbnails.has_complete(&tab.id, &tab.url) { continue; }
            self.preview_epoch += 1;
            let epoch = self.preview_epoch;
            let key = tab.id.clone();
            let proxy = self.proxy.clone();
            let view = browsing_webview(&mut self.context, self.web_environment.clone(), self.web_args.clone(), self.font_fingerprint_protection)
                .with_visible(false).with_focused(false)
                .with_theme(if self.state.theme == "dark" { wry::Theme::Dark } else { wry::Theme::Light })
                .with_background_color(surface_color(self.state.theme == "dark"))
                .with_navigation_handler(|url| model::is_web(&url) || url == "about:blank")
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                .with_download_started_handler(|_, _| false)
                .build_as_child(self.window.as_ref().unwrap())?;
            self.remember_web_environment(&view)?;
            crate::web_settings::apply(&view, &self.state.settings)?;
            permissions::deny_preview_requests(&view)?;
            let error_page = crate::error_page::install(&view, self.state.theme == "dark", &self.state.settings.language)?;
            crate::preview::observe_navigation(&view, move |stage| {
                let _ = proxy.send_event(Event::PreviewNavigation(key.clone(), epoch, stage));
            })?;
            view.set_bounds(self.page_bounds(self.primary))?;
            view.load_url(&tab.url)?;
            self.preview_renders.insert(tab.id, PreviewRender {
                view, error_page, source: tab.url, epoch, loading: true,
                load_deadline: Some(Instant::now() + crate::thumbnails::PREVIEW_LOAD_TIMEOUT),
                next_capture: None,
            });
        }
        self.sync_layout()?;
        Ok(())
    }
    fn capture_ready_previews(&mut self, now: Instant) {
        for (key, page) in &mut self.preview_renders {
            if page.next_capture.is_none_or(|due| due > now) || self.preview_captures.contains(key) {
                continue;
            }
            page.next_capture = None;
            let capture = self.preview_captures.start(key.clone(), now);
            let ticket = capture.ticket;
            let epoch = page.epoch;
            let fully_loaded = !page.loading;
            let id = key.clone();
            let proxy = self.proxy.clone();
            if self.thumbnail_encoder.capture(&page.view, Some(&capture.cancellation), move |image| {
                let _ = proxy.send_event(Event::PreviewThumbnail { id, epoch, ticket, fully_loaded, image });
            }).is_err() {
                let _ = self.proxy.send_event(Event::PreviewThumbnail {
                    id: key.clone(), epoch, ticket, fully_loaded, image: None,
                });
            }
        }
    }
    fn clear_preview_renders(&mut self) {
        self.preview_captures.clear();
        self.preview_renders.clear();
    }
    fn dismiss_tab_preview(&mut self) {
        let existed = self.tab_preview.take().is_some();
        self.clear_preview_renders();
        if existed {
            let _ = self.sync_layout();
            self.emit(json!({"type":"tabPreviewDismissed"}));
        }
    }
    /// Zigzag `TabSleep.sleepers`, with what the host knows: a page on screen,
    /// in the split, playing sound, loading or tried lately never sleeps.
    fn sleep_candidates(&self) -> Vec<crate::sleep::Candidate> {
        let favorites: std::collections::HashSet<&str> =
            self.state.favorites.iter().map(|f| f.id.as_str()).collect();
        let second = self.state.active().and_then(|t| t.split_with.as_deref());
        let now = model::now_secs();
        let mut candidates = Vec::new();
        for (id, page) in &self.pages {
            let Some(tab) = self.state.tabs.iter().find(|tab| &tab.id == id) else { continue };
            if !model::is_web(&tab.url) || self.state.keeps_site_awake(&tab.url) {
                continue;
            }
            if page.sleeping.get() || page.sleep_pending.get() {
                continue;
            }
            if page
                .sleep_failed_at
                .get()
                .is_some_and(|at| at.elapsed() < crate::sleep::RETRY_AFTER)
            {
                continue;
            }
            let favorite = tab
                .bookmark_id
                .as_ref()
                .is_some_and(|mark| favorites.contains(mark.as_str()));
            candidates.push(crate::sleep::Candidate {
                id: id.clone(),
                unseen: Duration::from_secs(now.saturating_sub(tab.last_activated)),
                can_sleep: !page.visible.get()
                    && id != &self.state.active_tab
                    && second != Some(id.as_str())
                    && !self.playing.contains(id)
                    && !tab.loading && !page.renderer.loading(),
                favorite,
            });
        }
        candidates
    }

    /// One timer tick: ask Zigzag's rule which background pages should give
    /// their memory back, then start suspending them two at a time.
    fn sleep_pass(&mut self) {
        if !self.ready || !self.state.onboarding.completed || !self.state.settings.sleep_tabs {
            return;
        }
        if self.pages.is_empty() {
            return;
        }
        let awake = self
            .pages
            .values()
            .filter(|page| !page.sleeping.get())
            .count();
        let memory = crate::sleep::pressure();
        let ids = crate::sleep::sleepers(
            &self.sleep_candidates(),
            awake,
            memory,
            &self.sleep_thresholds,
        );
        if ids.is_empty() {
            return;
        }
        self.sleep_queue.extend(ids);
        self.pump_sleep();
    }

    /// Zigzag's `StagedQueue`: at most two suspensions in flight, each one
    /// followed by the next through `Event::SleepDone`, so a long list of tabs
    /// never takes down their pages in one turn of the event loop.
    fn pump_sleep(&mut self) {
        if self.sleep_queue.is_empty() {
            return;
        }
        if !self.state.settings.sleep_tabs || !self.ready || !self.state.onboarding.completed {
            self.sleep_queue.clear();
            return;
        }
        let mut in_flight = self
            .pages
            .values()
            .filter(|page| page.sleep_pending.get())
            .count();
        while in_flight < 2 {
            let Some(id) = self.sleep_queue.pop_front() else { return };
            let Some(page) = self.pages.get(&id) else { continue };
            let Some(tab) = self.state.tabs.iter().find(|tab| tab.id == id) else { continue };
            if tab.loading || page.renderer.loading() || self.state.keeps_site_awake(&tab.url) {
                continue;
            }
            if page.sleeping.get() || page.sleep_pending.get() {
                continue;
            }
            let second = self.state.active().and_then(|t| t.split_with.as_deref());
            if page.visible.get()
                || id == self.state.active_tab
                || second == Some(id.as_str())
                || self.playing.contains(&id)
            {
                continue;
            }
            let Ok(web) = page.view.webview().cast::<ICoreWebView2_3>() else {
                page.sleep_failed_at.set(Some(Instant::now()));
                continue;
            };
            let proxy = self.proxy.clone();
            let sleeping = page.sleeping.clone();
            let pending = page.sleep_pending.clone();
            let callback_id = id.clone();
            let hwnd = page.view.hwnd().0 as isize;
            let handler = TrySuspendCompletedHandler::create(Box::new(move |result, suspended| {
                pending.set(false);
                let slept = result.is_ok() && suspended;
                if slept {
                    sleeping.set(true);
                }
                let _ = proxy.send_event(Event::SleepDone(callback_id.clone(), hwnd, slept));
                Ok(())
            }));
            // SAFETY: same live WebView on the UI thread; WebView2 owns the
            // handler until it invokes the completion.
            match unsafe { web.TrySuspend(&handler) } {
                Ok(()) => {
                    page.sleep_pending.set(true);
                    in_flight += 1;
                }
                Err(_) => page.sleep_failed_at.set(Some(Instant::now())),
            }
        }
    }

    /// A suspension finished. If the page came back on screen meanwhile (or the
    /// setting was turned off), wake it; otherwise tell the UI its row is asleep.
    fn sleep_done(&mut self, id: &str, slept: bool) {
        if let Some(page) = self.pages.get(id) {
            page.sleep_pending.set(false);
            if slept {
                let second = self.state.active().and_then(|t| t.split_with.as_deref());
                let stale = !self.state.settings.sleep_tabs
                    || page.renderer.loading()
                    || self.state.tabs.iter().find(|tab| tab.id == id)
                        .is_some_and(|tab| tab.loading || self.state.keeps_site_awake(&tab.url))
                    || page.visible.get()
                    || id == self.state.active_tab
                    || second == Some(id)
                    || self.playing.contains(id);
                if stale {
                    page.wake();
                }
                self.emit(json!({"type":"sleep","id":id,"asleep":page.sleeping.get()}));
            } else {
                page.sleep_failed_at.set(Some(Instant::now()));
            }
        }
        #[cfg(debug_assertions)]
        if std::env::var_os("ERA_SLEEP_LOG").is_some() {
            eprintln!(
                "Rove sleep: {id} {}",
                if slept { "asleep" } else { "refused" }
            );
        }
        self.pump_sleep();
    }

    /// Settings › 标签页 turned sleeping off: give every sleeping page back.
    fn wake_all_sleeping(&mut self) {
        self.sleep_queue.clear();
        for (id, page) in &self.pages {
            if page.wake() {
                self.emit(json!({"type":"sleep","id":id,"asleep":false}));
            }
        }
    }

    /// Applying an exception also resumes pages from that host that already slept.
    fn wake_exempt_sleeping(&self) {
        for tab in &self.state.tabs {
            if let Some(page) = self.pages.get(&tab.id) {
                if page.sleeping.get() && self.state.keeps_site_awake(&tab.url) && page.wake() {
                    self.emit(json!({"type":"sleep","id":tab.id,"asleep":false}));
                }
            }
        }
    }

    /// The runtime state the session doesn't hold: which loaded pages are asleep.
    fn publish_sleep_state(&self) {
        let ids: Vec<&str> = self
            .pages
            .iter()
            .filter(|(_, page)| page.sleeping.get())
            .map(|(id, _)| id.as_str())
            .collect();
        self.emit(json!({"type":"sleepState","ids":ids}));
    }

    fn pump_thumbnails(&mut self) {
        // Peek's full-size capture/animation has priority over background cards.
        if self.peek.is_some() {
            return;
        }
        // Hidden controllers stop painting. Use the capture slots for the
        // watched tabs first, then the active panes used by the overview.
        let watched = self.tab_preview.as_ref()
            .and_then(|(id, _)| self.preview_tabs(id))
            .unwrap_or_default();
        let visible = [
            Some(&self.state.active_tab),
            self.state.active().and_then(|tab| tab.split_with.as_ref()),
        ];
        let candidates: Vec<_> = watched.iter()
            .chain(visible.into_iter().flatten())
            .filter(|id| {
                !self.tab_captures.contains(id)
                    && self.pages.get(*id).is_some_and(|page| {
                        page.visible.get() && !page.sleeping.get()
                            && page.thumbnail_attempt != Some(page.thumbnail_version)
                    })
                    && self.state.tabs.iter().any(|tab| &tab.id == *id && !tab.loading)
            })
            .take(2usize.saturating_sub(self.tab_captures.len()))
            .cloned()
            .collect();
        for id in candidates {
            let page = self.pages.get_mut(&id).unwrap();
            page.thumbnail_attempt = Some(page.thumbnail_version);
            let url = page.url.clone();
            let version = page.thumbnail_version;
            let capture = self.tab_captures.start(id.clone(), Instant::now());
            let ticket = capture.ticket;
            let proxy = self.proxy.clone();
            let callback_id = id.clone();
            let callback_url = url.clone();
            let result = self.thumbnail_encoder.capture(&page.view, Some(&capture.cancellation), move |image| {
                let _ = proxy.send_event(Event::Thumbnail {
                    id: callback_id, url: callback_url, version, ticket, image,
                });
            });
            if result.is_err() {
                let _ = self.proxy.send_event(Event::Thumbnail { id, url, version, ticket, image: None });
            }
        }
    }
    fn schedule_tab_capture(&mut self) {
        self.next_tab_capture.get_or_insert(Instant::now() + crate::thumbnails::SETTLE);
    }
    fn discard_closed_tab_captures(&mut self) {
        if self.tab_captures.retain(|id| self.pages.contains_key(id)) {
            self.schedule_tab_capture();
        }
    }
    fn advance_thumbnail_work(&mut self, now: Instant) {
        let mut unavailable = self.preview_captures.expire(now);
        unavailable.retain(|id| {
            self.preview_renders.get(id)
                .is_some_and(|render| !render.loading && render.next_capture.is_none())
        });
        for (id, render) in &mut self.preview_renders {
            if render.load_deadline.is_some_and(|due| due <= now) {
                render.load_deadline = None;
                if render.loading { unavailable.push(id.clone()); }
            }
        }
        for id in unavailable {
            if self.thumbnails.image(&id).is_none() {
                self.emit(json!({"type":"tabPreviewUnavailable","id":id}));
            }
        }
        self.capture_ready_previews(now);

        let timed_out = !self.tab_captures.expire(now).is_empty();
        let tabs_ready = self.next_tab_capture.is_some_and(|due| due <= now);
        if tabs_ready { self.next_tab_capture = None; }
        if tabs_ready || timed_out { self.pump_thumbnails(); }
    }
    fn can_split_peek(&self, peek: &Peek) -> bool {
        peek.phase != PeekPhase::Closing
            && self.state.active_space == peek.tab.space_id
            && self.state.active().is_some_and(|source| {
                source.id == peek.source_id && source.space_id == peek.tab.space_id
                    && model::is_web(&source.url) && source.split_with.is_none()
                    && !self.state.tabs.iter().any(|tab| tab.split_with.as_deref() == Some(source.id.as_str()))
            })
    }
    fn publish_peek(&self) {
        let peek = self.peek.as_ref();
        self.emit(json!({
            "type": "peek",
            "peek": peek.map(|p| &p.tab),
            "phase": peek.map(|p| p.phase),
            "ticket": peek.map(|p| p.ticket),
            "origin": peek.and_then(|p| p.origin),
            "canSplit": peek.is_some_and(|p| self.can_split_peek(p)),
            "backgroundReady": true,
        }));
    }
    fn open_peek(
        &mut self,
        url: &str,
        origin: Option<Point>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.dismiss_tab_preview();
        let url = model::normalize(url)?;
        if !model::is_web(&url) {
            return Err("Peek 仅支持 HTTP 和 HTTPS 网页".into());
        }
        let tab = Tab {
            id: uuid::Uuid::new_v4().to_string(),
            space_id: self.state.active_space.clone(),
            title: url::Url::parse(&url)?.host_str().unwrap_or("Peek").into(),
            url,
            pinned: false,
            bookmark_id: None,
            loading: true,
            favicon: None,
            split_with: None,
            muted: false,
            zoom: None,
            custom_title: None,
            last_activated: model::now_secs(),
        };
        let page = self.build_page(&tab)?;
        // Replacing a Peek drops its controller, without stacking temporary tabs.
        self.peek = Some(Peek {
            source_id: self.state.active_tab.clone(),
            tab,
            page,
            rect: None,
            shown: Cell::new(false),
            origin: origin.filter(|p| p.valid()),
            phase: PeekPhase::Opening,
            ticket: 1,
            surface: None,
            surface_sent: false,
            opening_capture: false,
            moving: false,
        });
        self.peek_visible.set(true);
        self.publish_peek();
        self.sync()?;
        Ok(())
    }
    fn request_peek_close(&mut self) {
        let Some(peek) = self.peek.as_mut() else {
            return;
        };
        if peek.phase == PeekPhase::Closing {
            return;
        }
        let capture = peek.phase == PeekPhase::Open && peek.shown.get();
        peek.phase = PeekPhase::Closing;
        peek.ticket += 1;
        peek.surface_sent = false;
        peek.moving = false;
        let id = peek.tab.id.clone();
        let ticket = peek.ticket;
        let proxy = self.proxy.clone();
        if capture {
            let p = proxy.clone();
            let capture_id = id.clone();
            let _ = crate::capture::background(&peek.page.view, move |image| {
                let _ = p.send_event(Event::PeekSurface(capture_id, ticket, image));
            });
            // A busy renderer must not delay dismissing the browser UI indefinitely.
            let timeout_id = id.clone();
            let fallback = proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(750));
                let _ = fallback.send_event(Event::PeekSurface(timeout_id, ticket, None));
            });
        } else {
            let _ = proxy.send_event(Event::PeekSurface(id, ticket, peek.surface.clone()));
        }
        // The live controller remains visible until Vue has decoded the proxy and acknowledges it.
        self.publish_peek();
    }
    fn capture_opening_surface(&mut self) {
        let Some(p) = self.peek.as_mut().filter(|p| {
            p.phase == PeekPhase::Opening
                && p.rect.is_some()
                && !p.tab.loading
                && !p.opening_capture
        }) else {
            return;
        };
        p.opening_capture = true;
        let proxy = self.proxy.clone();
        let id = p.tab.id.clone();
        let ticket = p.ticket;
        let _ = crate::capture::background(&p.page.view, move |image| {
            let _ = proxy.send_event(Event::PeekSurface(id, ticket, image));
        });
    }
    fn peek_origin(&self, source: &str, point: Option<Point>) -> Option<Point> {
        let rect = if let Some(p) = self.peek.as_ref().filter(|p| p.tab.id == source) {
            p.rect
        } else if source == self.state.active_tab {
            Some(self.primary)
        } else {
            self.secondary
        }?;
        if let Some(p) = point {
            return Some(Point {
                x: rect.x + p.x * rect.width,
                y: rect.y + p.y * rect.height,
            });
        }
        let ui = self.ui.as_ref()?;
        let mut cursor = POINT::default();
        // Both calls use physical pixels; convert once into the same logical units as DOM bounds.
        if unsafe { GetCursorPos(&mut cursor) }.is_ok()
            && unsafe { ScreenToClient(ui.hwnd(), &mut cursor) }.as_bool()
        {
            let scale = self.window.as_ref()?.scale_factor();
            let p = Point {
                x: cursor.x as f64 / scale,
                y: cursor.y as f64 / scale,
            };
            if p.x >= rect.x
                && p.x <= rect.x + rect.width
                && p.y >= rect.y
                && p.y <= rect.y + rect.height
            {
                return Some(p);
            }
        }
        None
    }
    fn page_closed(&mut self, id: &str) {
        // Wry has already destroyed the HWND. Closing it through the animated
        // tab command would try to capture the old pane and dismiss unrelated Peek.
        if self.peek.as_ref().is_some_and(|peek| peek.tab.id == id) {
            self.close_find(true);
            self.close_peek();
            return;
        }
        let visible = self.state.visible_tab(id);
        if visible && self.peek.is_none() {
            self.close_find(true);
            self.close_extension_menu();
        }
        if self.reader.as_ref().is_some_and(|reader| reader.id == id) {
            self.reader.take();
            self.publish_reader();
        }
        self.pages.remove(id);
        self.playing.remove(id);
        self.state.close(id);
        self.save();
        self.publish();
        if self.peek.as_ref().is_some_and(|peek| peek.source_id == id) {
            self.close_peek();
        } else if let Err(error) = self.sync() {
            self.error(error);
        } else if visible && self.peek.is_none() && !self.overlay {
            self.focus_page_or_ui();
        }
    }
    fn close_peek(&mut self) {
        self.close_page_menu();
        if self.peek.take().is_none() {
            return;
        }
        self.peek_visible.set(false);
        if let Err(e) = self.sync() {
            self.error(e)
        }
        // Source pages keep rendering beneath the popup throughout Peek dismissal.
        self.schedule_tab_capture();
        self.publish_peek();
        self.emit_active_zoom();
        if !self.overlay {
            if let Some(p) = self.page() {
                let _ = p.focus();
            }
        }
    }
    fn promote_peek(&mut self, split_id: Option<&str>) {
        if let Some(id) = split_id {
            if !self.peek.as_ref().is_some_and(|peek| peek.tab.id == id && self.can_split_peek(peek)) {
                return;
            }
        }
        if self.state.tabs.len() >= 256 {
            self.error("已达到 256 个标签页上限");
            return;
        }
        let Some(peek) = self.peek.take() else { return };
        self.peek_visible.set(false);
        let id = peek.tab.id.clone();
        if self.state.settings.remember_history { self.session_writer.visit(&peek.tab.title, &peek.tab.url); }
        self.state.tabs.push(peek.tab);
        if split_id.is_some() {
            // The source is still active; keep it as the primary (left) pane.
            if let Some(source) = self.state.tabs.iter_mut().find(|tab| tab.id == peek.source_id) {
                source.split_with = Some(id.clone());
            }
        } else {
            self.state.activate(&id);
        }
        // Transfer the same controller: DOM, scroll, JS state and navigation stack remain intact.
        self.pages.insert(id, peek.page);
        self.publish_peek();
        self.save();
        self.publish();
        if let Err(e) = self.sync() {
            self.error(e)
        }
        self.schedule_tab_capture();
        if let Some(p) = self.page() {
            let _ = p.focus();
        }
    }
    // Clip a translated page at the parent window, without resizing its renderer.
    fn page_bounds(&self, r: Rect) -> wry::Rect {
        let window = self.window.as_ref().unwrap();
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let y = r.y.max(32.).min(size.height);
        wry::Rect {
            position: LogicalPosition::new(r.x, y).into(),
            size: LogicalSize::new(r.width.min(size.width), r.height.min(size.height - y)).into(),
        }
    }
    fn bounds(&self, r: Rect) -> wry::Rect {
        let size = self
            .window
            .as_ref()
            .unwrap()
            .inner_size()
            .to_logical::<f64>(self.window.as_ref().unwrap().scale_factor());
        let x = r.x.max(0.).min(size.width);
        let y = r.y.max(32.).min(size.height);
        wry::Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(
                r.width.min((size.width - x).max(0.)),
                r.height.min((size.height - y).max(0.)),
            )
            .into(),
        }
    }
    // A warm switch between regular pages in the same space changes only
    // the active ID. Structural changes and transient surfaces need full sync.
    fn warm_switch_from(&self, id: &str) -> Option<String> {
        if !self.state.onboarding.completed || self.window.is_none()
            || self.overlay || self.space_form_open() || self.quit_pending
            || self.reader.is_some() || self.reader_request.is_some()
            || self.peek.is_some() || self.tab_preview.is_some() || !self.preview_renders.is_empty()
            || self.fullscreen_page.is_some() || self.page_menu.is_some()
            || self.split_exit.is_some() || self.split_entry_pending || self.presented_split.is_some()
            || self.sidebar_motion || self.live_resize || self.sidebar_expected_width.is_some()
            || self.sidebar_handle.as_ref().is_some_and(|handle| handle.busy())
            || self.split_handle.as_ref().is_some_and(|handle| handle.busy())
            || self.primary.width <= 0. || self.primary.height <= 0.
        {
            return None;
        }
        let from = self.state.active()?;
        if from.id == id || self.state.bookmark(id).is_some() {
            return None;
        }
        let to = self.state.tabs.iter().find(|tab| tab.id == id)?;
        for tab in [from, to] {
            let page = self.pages.get(&tab.id)?;
            if tab.space_id != self.state.active_space || tab.split_with.is_some()
                || tab.pinned || tab.bookmark_id.is_some() || !model::is_web(&tab.url)
                || page.url != tab.url || page.resize_surface.dragging()
                || page.resize_surface.relocating()
            {
                return None;
            }
        }
        (self.pages[&from.id].visible.get() && !self.pages[id].visible.get())
            .then(|| from.id.clone())
    }
    fn sync_warm_switch(&mut self, from: &str) -> Result<(), Box<dyn std::error::Error>> {
        // Keep the site-bound grant tied to the active page even on the fast path.
        self.reconcile_codex_share();
        let to = self.state.active_tab.clone();
        self.sync_layout_for(Some([from, &to]))
    }
    fn sync(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.reconcile_codex_share();
        if self.window.is_none() {
            return Ok(());
        }
        self.close_page_menu();
        self.reconcile_page_fullscreen()?;
        if !self.state.onboarding.completed { return self.sync_layout(); }
        // The controller helpers need mutable access to App. Own just the IDs
        // so the index can be reused without cloning tabs or their favicons.
        let mut tab_positions = HashMap::with_capacity(self.state.tabs.len());
        for (index, tab) in self.state.tabs.iter().enumerate() {
            tab_positions.entry(tab.id.clone()).or_insert(index);
        }
        if self.reader.as_ref().is_some_and(|reader| {
            !self.state.visible_tab(&reader.id)
                || tab_positions.get(&reader.id).is_none_or(|&index| self.state.tabs[index].url != reader.url)
        }) {
            self.close_reader();
        }
        if self.reader_request.as_ref().is_some_and(|(id, url, _)| {
            !self.state.visible_tab(id)
                || tab_positions.get(id).is_none_or(|&index| self.state.tabs[index].url != *url)
        }) {
            self.reader_request = None;
            self.reader_epoch += 1;
            self.publish_reader();
        }
        self.reader_available.retain(|id, _| tab_positions.contains_key(id));
        // State is already saved/published, but both controllers must outlive
        // the departing snapshot. Its completion event performs the cleanup.
        if self.split_exit.is_some() { return self.sync_layout(); }
        // Release native mouse capture and controller references before a tab
        // switch or close can destroy the pages the handle was resizing.
        self.finish_split_resize();
        self.sidebar_expected_width = None;
        if let Some(handle) = &self.sidebar_handle { handle.configure(None)?; }
        if let Some(handle) = &self.split_handle {
            handle.configure(None)?;
        }
        if self
            .tab_preview
            .as_ref()
            .is_some_and(|(id, _)| self.preview_tabs(id).is_none())
        {
            self.dismiss_tab_preview();
        }
        self.pages.retain(|id, _| {
            tab_positions.get(id).is_some_and(|&index| model::is_tab_page(&self.state.tabs[index].url))
        });
        self.discard_closed_tab_captures();
        if !self.thumbnails.is_empty() {
            let saved_sources: HashMap<_, _> = self.state.pins.iter().chain(&self.state.favorites)
                .map(|saved| (saved.id.as_str(), saved.url.as_str()))
                .collect();
            self.thumbnails.retain_sources(|id, url| {
                saved_sources.get(id).copied()
                    .or_else(|| tab_positions.get(id).map(|&index| self.state.tabs[index].url.as_str()))
                    == Some(url)
            });
        }
        let active = tab_positions.get(&self.state.active_tab).copied();
        let second = active.and_then(|index| self.state.tabs[index].split_with.as_ref())
            .and_then(|id| tab_positions.get(id)).copied();
        // Create on first activation. Previously opened pages stay alive but are hidden.
        for index in active.into_iter().chain(second) {
            let tab = &self.state.tabs[index];
            if !self.pages.contains_key(&tab.id) && model::is_tab_page(&tab.url) {
                let tab = tab.clone();
                let page = self.build_page(&tab)?;
                self.pages.insert(tab.id, page);
            }
        }
        let changed: Vec<_> = self
            .pages
            .iter()
            .filter(|(id, page)| {
                tab_positions.get(*id).is_some_and(|&index| self.state.tabs[index].url != page.url)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in changed {
            self.invalidate_thumbnail(&id);
            if self.pages.get(&id).is_some_and(Page::wake) {
                self.emit(json!({"type":"sleep","id":id,"asleep":false}));
            }
        }
        for (id, page) in &mut self.pages {
            if let Some(&index) = tab_positions.get(id) {
                let tab = &self.state.tabs[index];
                page.navigation.bookmarked.set(tab.bookmark_id.is_some());
                if page.url != tab.url {
                    page.navigation.host_navigation.set(true);
                    page.load_url(&tab.url, false)?;
                    page.url = tab.url.clone();
                }
            }
        }
        for page in self.pages.values().chain(self.peek.iter().map(|p| &p.page)) {
            page.set_theme(self.state.theme == "dark")?;
        }
        for render in self.preview_renders.values() {
            render.error_page.set_theme(&render.view, self.state.theme == "dark");
        }
        self.sync_layout()
    }
    fn space_creation_open(&self) -> bool {
        self.popup_state.get("spaceCreation").is_some_and(|v| !v.is_null())
    }
    fn space_form_open(&self) -> bool {
        self.space_creation_open() || self.popup_state.get("spaceEditor").is_some_and(|v| !v.is_null())
    }
    // Layout messages arrive every frame during sidebar motion. They must not
    // create/navigate pages, touch profile settings, or repeat ShowWindow calls.
    fn sync_page_bounds(&self) -> Result<bool, Box<dyn std::error::Error>> {
        self.sync_page_bounds_for(None)
    }
    fn sync_page_bounds_for<'a>(&'a self, switched: Option<[&'a str; 2]>) -> Result<bool, Box<dyn std::error::Error>> {
        if let Some((id, hwnd)) = &self.fullscreen_page {
            if let (Some(window), Some(page)) = (&self.window, self.page_with_handle(id, *hwnd)) {
                let size = window.inner_size();
                if size.width > 0 && size.height > 0 {
                    page.clip.clear(page.view.hwnd())?;
                    page.set_window_bounds(wry::Rect {
                        position: PhysicalPosition::new(0, 0).into(),
                        size: size.into(),
                    }, window.scale_factor())?;
                    page.sync_viewport()?;
                }
            }
            return Ok(false);
        }
        if self.split_exit.is_some() { return Ok(false); }
        if self.split_entry_pending && self.overlay { return Ok(false); }
        if self.split_handle.as_ref().is_some_and(|handle| handle.dragging())
            || self.sidebar_handle.as_ref().is_some_and(|handle| handle.dragging()) {
            return Ok(false);
        }
        let Some(window) = &self.window else {
            return Ok(false);
        };
        if !self.state.onboarding.completed || self.space_creation_open() {
            let changed = self.pages.values().chain(self.peek.iter().map(|peek| &peek.page)).any(|page| page.visible.get());
            for page in self.pages.values().chain(self.peek.iter().map(|peek| &peek.page)) { page.set_visible(false)?; }
            if let Some(reader) = &self.reader { reader.original.set_visible(false)?; }
            if let Some(handle) = &self.split_handle { handle.configure(None)?; }
            if let Some(handle) = &self.sidebar_handle { handle.configure(None)?; }
            return Ok(changed);
        }
        let mut visibility_changed = false;
        let mut visibility = Vec::new();
        let mut focus_peek = false;
        let second = self.state.active().and_then(|t| t.split_with.as_ref());
        // The sidebar pickers and tab drag UI both sit below native page windows.
        let cutouts = if self.popup_state.get("spaceEditor").is_some_and(|v| !v.is_null()) {
            ["spaceThemeRect", "spaceIconRect"].map(|key| {
                self.popup_state.get(key)
                    .and_then(|value| serde_json::from_value::<Rect>(value.clone()).ok())
                    .filter(Rect::valid)
            })
        } else {
            self.tab_drag_cutouts
        };
        let page_cutouts = |pane: Rect| cutouts.map(|cutout| {
            cutout.filter(|r| r.x < pane.x + pane.width && r.x + r.width > pane.x
                && r.y < pane.y + pane.height && r.y + r.height > pane.y)
                .map(|r| Rect { x: r.x - pane.x, y: r.y - pane.y, ..r })
        });
        let watched = self
            .tab_preview
            .as_ref()
            .and_then(|(id, _)| self.preview_tabs(id))
            .unwrap_or_default();
        let mut layout_page = |id: &'a str, page: &'a Page| -> Result<(), Box<dyn std::error::Error>> {
            let r = if id == self.state.active_tab.as_str() {
                Some(self.primary)
            } else if second.is_some_and(|second| second == id) {
                self.secondary
            } else {
                None
            };
            if let Some(r) = r.filter(|r| r.width > 0. && r.height > 0.) {
                // A frozen preview defers WebView2 reflow until release. Keep both
                // split viewports live as the sidebar moves their shared edge.
                if self.sidebar_motion && self.state.settings.animation_enabled("sidebarBlur") && second.is_none() && !self.overlay && self.peek.is_none()
                    && page.visible.get() && !page.resize_surface.dragging()
                    && !page.resize_surface.relocating() && !self.resize_appearance.reduce_motion {
                    if let Some(bounds) = page.bounds.get() {
                        page.resize_surface.begin_blur(bounds, r.corners, window.scale_factor())?;
                    }
                }
                page.set_window_bounds(self.page_bounds(r), window.scale_factor())?;
                if !page.resize_surface.dragging() {
                    page.clip.apply_with_cutouts(page.view.hwnd(), r.corners, window.scale_factor(), page_cutouts(r))?;
                }
                visibility_changed |= !page.visible.get();
                visibility.push((Some(id), page, true));
            } else {
                // WebView2 stops painting IsVisible=false controllers. Let only the
                // watched pages render behind the trusted UI while their card is up.
                let visible = watched.iter().any(|watched| watched == id);
                visibility_changed |= page.visible.get() != visible;
                visibility.push((Some(id), page, visible));
            }
            Ok(())
        };
        if let Some(ids) = switched {
            for id in ids {
                if let Some(page) = self.pages.get(id) { layout_page(id, page)?; }
            }
        } else {
            for (id, page) in &self.pages { layout_page(id.as_str(), page)?; }
        }
        if let Some(peek) = &self.peek {
            if let Some(r) = peek.rect.filter(|r| r.width > 0. && r.height > 0.) {
                let visible = peek.phase == PeekPhase::Open
                        || (peek.phase == PeekPhase::Closing && !peek.moving && peek.shown.get());
                let was_visible = peek.shown.replace(visible);
                visibility_changed |= was_visible != visible;
                peek.page.set_window_bounds(self.bounds(r), window.scale_factor())?;
                peek.page
                    .clip
                    .apply(peek.page.view.hwnd(), r.corners, window.scale_factor())?;
                visibility.push((None, &peek.page, visible));
                focus_peek = !was_visible && visible;
            } else {
                visibility_changed |= peek.shown.get();
                peek.shown.set(false);
                visibility.push((None, &peek.page, false));
            }
        }
        if let Some(reader) = &self.reader {
            let rect = if reader.id == self.state.active_tab { Some(self.primary) }
                else if second == Some(&reader.id) { self.secondary } else { None };
            if let Some(rect) = rect.filter(|r| r.width > 0. && r.height > 0.) {
                // Keep the preserved page behind the transparent paper through
                // entry/exit, with matching split bounds and popup cutouts.
                let original = &reader.original;
                original.set_window_bounds(self.page_bounds(rect), window.scale_factor())?;
                original.sync_viewport()?;
                original.clip.apply_with_cutouts(original.view.hwnd(), rect.corners, window.scale_factor(), page_cutouts(rect))?;
                original.set_visible(reader.transitioning)?;
                if reader.transitioning {
                    if let Some(page) = self.pages.get(&reader.id) {
                        unsafe { SetWindowPos(original.view.hwnd(), Some(page.view.hwnd()), 0, 0, 0, 0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?; }
                    }
                }
            } else { reader.original.set_visible(false)?; }
        }
        // Both live edges move together before either renderer reflows.
        if switched.is_some() {
            for (_, page, _) in &visibility { page.sync_viewport()?; }
        } else {
            for page in self.pages.values().chain(self.peek.iter().map(|p| &p.page)) {
                page.sync_viewport()?;
            }
        }
        if let [(Some(_), previous, false), (Some(_), next, true)] = visibility.as_slice() {
            if switched.is_some() {
                // The ordinary passes below also finish a failed native swap.
                let _ = next.show_in_place_of(previous);
            }
        }
        // Full layouts can visit pages in any order. Cover the shell before
        // hiding outgoing pages, including when switching to a pinned tab.
        for &(id, page, visible) in &visibility {
            if !visible { continue; }
            page.set_visible(true)?;
            if page.wake() {
                if let Some(id) = id {
                    self.emit(json!({"type":"sleep","id":id,"asleep":false}));
                }
            }
        }
        for (_, page, visible) in visibility {
            if !visible { page.set_visible(false)?; }
        }
        if focus_peek {
            if let Some(peek) = &self.peek { peek.page.view.focus()?; }
        }
        if let Some(handle) = &self.split_handle {
            let config = self.secondary.filter(|r| r.width > 0. && r.height > 0.)
                .filter(|_| second.is_some() && !self.overlay && self.peek.is_none())
                .map(|secondary| crate::split::Config {
                    animate_resize: self.state.settings.animation_enabled("splitResize"),
                    id: self.state.active_tab.clone(),
                    other: second.unwrap().clone(),
                    layout: crate::split::Layout { primary: self.primary, secondary },
                    scale: window.scale_factor(),
                    left: self.pages.get(&self.state.active_tab).map(Page::split_pane),
                    right: second.and_then(|id| self.pages.get(id)).map(Page::split_pane),
                });
            handle.configure(config)?;
        }
        if let Some(handle) = &self.sidebar_handle {
            let config = self.sidebar_rect.filter(|r| r.width > 0. && r.height > 0.)
                .filter(|_| !self.state.sidebar_collapsed && !self.state.settings.horizontal_tabs
                    && !self.overlay && self.peek.is_none() && self.tab_preview.is_none())
                .zip(self.layout_viewport)
                .map(|(rect, viewport)| crate::sidebar::Config {
                    id: self.state.active_tab.clone(), other: second.cloned(),
                    primary: self.primary, secondary: self.secondary, handle: rect,
                    preferred: self.state.sidebar_width, split_ratio: self.state.active_split_ratio(),
                    full_animation: self.state.settings.animation_enabled("sidebarResize")
                        && !self.state.settings.reduce_motion,
                    viewport, scale: window.scale_factor(),
                    left: self.pages.get(&self.state.active_tab).map(Page::split_pane),
                    right: second.and_then(|id| self.pages.get(id)).map(Page::split_pane),
                });
            handle.configure(config)?;
        }
        Ok(visibility_changed)
    }
    fn receive_split_resize(&mut self) {
        let Some(update) = self.split_handle.as_ref().and_then(|handle| handle.take_update()) else { return; };
        if let Some(ratio) = update.committed_ratio {
            if self.state.set_split_ratio(&update.id, &update.other, ratio) {
                self.save();
                self.publish();
            }
        }
        // A tab switch, close or a new split can invalidate a queued update.
        // Never apply the previous pair's dimensions to the new page.
        if update.id != self.state.active_tab || self.state.active().and_then(|t| t.split_with.as_ref()) != Some(&update.other) {
            self.live_resize = false;
            return;
        }
        self.primary = update.layout.primary;
        self.secondary = Some(update.layout.secondary);
        self.live_resize = update.resizing;
        // The mouse callback already resized the pages. This only updates the
        // shell headers and drag decoration, without another renderer round trip.
        if let Some(ui) = &self.ui {
            let event = json!({
                "type": "splitResize", "id": update.id, "other": update.other,
                "ratio": update.layout.ratio(), "resizing": update.resizing,
                "preferredRatio": (!update.resizing).then(|| self.state.active_split_ratio()),
            });
            let _ = ui.evaluate_script(&format!("window.__ERA_RECEIVE__?.({event})"));
        }
        if let Some(error) = update.error { self.error(error); }
    }
    fn swap_split(&mut self, id: &str, other: &str) -> Result<(), Box<dyn std::error::Error>> {
        if self.state.active_tab != id || self.state.active().and_then(|tab| tab.split_with.as_deref()) != Some(other) {
            return Ok(());
        }
        self.dismiss_tab_preview();
        self.finish_split_resize();
        let Some((window, secondary)) = self.window.as_ref().zip(self.secondary) else { return Ok(()); };
        let scale = window.scale_factor();
        let layout = crate::split::Layout { primary: self.primary, secondary };
        self.state.apply(&Command::SwapSplit { id: id.into(), other: other.into() })?;
        if self.state.active_tab != other { return Ok(()); }
        // Match PageArea's floored left edge. Exchanging rounded widths can
        // differ by one CSS pixel and cancel both snapshots on the next layout.
        let swapped = layout.with_ratio(self.state.active_split_ratio());
        self.pending_layout.take();
        self.primary = swapped.primary;
        self.secondary = Some(swapped.secondary);
        self.live_resize = false;
        self.split_entry_pending = false;
        self.presented_split = Some((other.into(), id.into()));

        let animate = (|| -> Result<(), Box<dyn std::error::Error>> {
            if !self.state.settings.animation_enabled("splitSwap") { return Ok(()); }
            let panes: Vec<_> = [(other, layout.secondary, swapped.primary, -1.), (id, layout.primary, swapped.secondary, 1.)]
                .into_iter().filter_map(|(id, from, to, edge)| {
                    let page = self.pages.get(id).filter(|page| page.visible.get())?;
                    Some((page.split_pane(), page.bounds.get()?, from, to, edge))
                }).collect();
            let clock = crate::resize_surface::SwapClock::new(panes.len());
            for (pane, bounds, from, to, edge) in panes {
                let rect = self.page_bounds(to);
                let position = rect.position.to_physical::<i32>(scale);
                let size = rect.size.to_physical::<i32>(scale);
                let destination = [position.x, position.y, size.width, size.height];
                pane.surface.clone().swap_to(bounds, from.corners, scale, destination, edge, clock.clone(), Box::new(move || {
                    unsafe {
                        SetWindowPos(pane.hwnd, None, destination[0], destination[1], destination[2], destination[3], SWP_NOACTIVATE | SWP_NOZORDER)?;
                        if pane.viewport.get() != Some([destination[2], destination[3]]) {
                            pane.controller.SetBounds(RECT { left: 0, top: 0, right: destination[2], bottom: destination[3] })?;
                            pane.viewport.set(Some([destination[2], destination[3]]));
                        }
                    }
                    pane.bounds.set(Some(destination));
                    pane.clip.apply(pane.hwnd, to.corners, scale)
                }))?;
            }
            Ok(())
        })();
        if let Err(error) = animate {
            self.finish_split_resize();
            self.error(error);
        }
        self.save();
        self.publish();
        self.sync_layout()?;
        self.emit_active_zoom();
        Ok(())
    }
    fn animate_split_entry(&mut self) {
        if !self.split_entry_pending || self.live_resize || self.overlay || self.peek.is_some() || self.fullscreen_page.is_some() { return; }
        self.split_entry_pending = false;
        let current = self.state.active().and_then(|tab| tab.split_with.as_ref())
            .map(|other| (self.state.active_tab.clone(), other.clone()));
        if current != self.presented_split { return; }
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let Some(window) = &self.window else { return Ok(()); };
            let Some((left, right)) = current.as_ref() else { return Ok(()); };
            let scale = window.scale_factor();
            let incoming = self.pages.get(right).map(|page| page.resize_surface.clone());
            let mut outgoing = None;
            if let Some(page) = self.pages.get(left).filter(|page| page.visible.get()) {
                if let Some(from) = page.bounds.get() {
                    let rect = self.page_bounds(self.primary);
                    let position = rect.position.to_physical::<i32>(scale);
                    let size = rect.size.to_physical::<i32>(scale);
                    let to = [position.x, position.y, size.width, size.height];
                    if from != to {
                        // Keep the full-width renderer above the newly shown
                        // sibling until the split preview has taken over.
                        if let Some(other) = self.pages.get(right) {
                            unsafe {
                                SetWindowPos(other.view.hwnd(), Some(page.view.hwnd()), 0, 0, 0, 0,
                                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?;
                            }
                        }
                        page.resize_surface.begin_split(from, self.primary.corners, scale)?;
                        let hwnd = page.view.hwnd();
                        let controller = page.view.controller();
                        let viewport = page.viewport.clone();
                        let clip = page.clip.clone();
                        let corners = self.primary.corners;
                        let incoming = incoming.clone();
                        let cancelled = incoming.clone();
                        page.resize_surface.relocate(to, Box::new(move || {
                            unsafe {
                                SetWindowPos(hwnd, None, to[0], to[1], to[2], to[3], SWP_NOACTIVATE | SWP_NOZORDER)?;
                                controller.SetBounds(RECT { left: 0, top: 0, right: to[2], bottom: to[3] })?;
                            }
                            clip.apply(hwnd, corners, scale)?;
                            viewport.set(Some([to[2], to[3]]));
                            Ok(())
                        }), Box::new(move || {
                            if let Some(surface) = incoming { surface.reveal_entry()?; }
                            Ok(())
                        }), Box::new(move || {
                            if let Some(surface) = cancelled { surface.end(); }
                            Ok(())
                        }));
                        outgoing = Some(page.resize_surface.clone());
                    }
                }
            }
            self.sync_layout()?;
            if let Some((page, rect)) = self.pages.get(right).zip(self.secondary) {
                if let Some(bounds) = page.bounds.get() {
                    if let Some(surface) = outgoing.as_ref() {
                        page.resize_surface.stage_entry(surface, bounds, rect.corners, scale)?;
                    } else {
                        page.resize_surface.enter(bounds, rect.corners, scale, -1.)?;
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            for page in self.pages.values() { page.resize_surface.end(); }
            if let Err(error) = self.sync_layout() { self.error(error); }
            self.error(error);
        }
    }
    fn begin_split_exit(&mut self, command: &Command) -> Result<bool, Box<dyn std::error::Error>> {
        if !self.state.settings.animation_enabled("splitExit") { return Ok(false); }
        if self.fullscreen_page.is_some() { return Ok(false); }
        let Some(active) = self.state.active() else { return Ok(false); };
        let Some(other) = active.split_with.as_ref() else { return Ok(false); };
        let left = active.id.clone();
        let right = other.clone();
        let (keeper, departing, side) = match command {
            Command::Unsplit { keep_right: true } => (right, left, -1.),
            Command::Unsplit { .. } => (left, right, 1.),
            Command::Close { id } if id.as_ref().unwrap_or(&left) == &left => (right, left, -1.),
            Command::Close { id: Some(id) } if id == &right => (left, right, 1.),
            _ => return Ok(false),
        };
        let Some(window) = &self.window else { return Ok(false); };
        let scale = window.scale_factor();
        if self.peek.is_some() || self.secondary.is_none()
            || [&keeper, &departing].iter().any(|id| self.pages.get(*id)
                .is_none_or(|page| !page.visible.get() || page.bounds.get().is_none())) {
            return Ok(false);
        }
        if let Some(handle) = &self.split_handle { handle.cancel(); handle.configure(None)?; }
        if let Some(handle) = &self.sidebar_handle { handle.cancel(); handle.configure(None)?; }
        self.receive_split_resize();
        self.receive_sidebar_resize();
        self.pending_layout.take();
        self.sidebar_motion = false;
        self.live_resize = false;
        self.split_entry_pending = false;
        for id in [&keeper, &departing] {
            let page = &self.pages[id];
            let corners = if id == &self.state.active_tab { self.primary.corners }
                else { self.secondary.unwrap().corners };
            let bounds = page.resize_surface.hold(page.bounds.get().unwrap(), corners, scale)?;
            page.bounds.set(Some(bounds));
        }
        self.split_exit_ticket = self.split_exit_ticket.wrapping_add(1);
        let ticket = self.split_exit_ticket;
        let proxy = self.proxy.clone();
        self.pages[&departing].resize_surface.exit(side, Box::new(move || {
            let _ = proxy.send_event(Event::SplitExited(ticket));
            Ok(())
        }))?;
        self.split_exit = Some(SplitExit { keeper, departing, ticket, departed: false, layout_ready: false });
        Ok(true)
    }
    fn recover_split_exit(&mut self) {
        if !self.split_exit.as_ref().is_some_and(|exit| exit.departed && exit.layout_ready) { return; }
        let exit = self.split_exit.take().unwrap();
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let Some(page) = self.pages.get(&exit.keeper) else { return Ok(()); };
            let Some(window) = &self.window else { return Ok(()); };
            let scale = window.scale_factor();
            let rect = self.page_bounds(self.primary);
            let position = rect.position.to_physical::<i32>(scale);
            let size = rect.size.to_physical::<i32>(scale);
            let to = [position.x, position.y, size.width, size.height];
            let hwnd = page.view.hwnd();
            let controller = page.view.controller();
            let viewport = page.viewport.clone();
            let clip = page.clip.clone();
            let corners = self.primary.corners;
            page.resize_surface.relocate(to, Box::new(move || {
                unsafe {
                    SetWindowPos(hwnd, None, to[0], to[1], to[2], to[3], SWP_NOACTIVATE | SWP_NOZORDER)?;
                    controller.SetBounds(RECT { left: 0, top: 0, right: to[2], bottom: to[3] })?;
                }
                clip.apply(hwnd, corners, scale)?;
                viewport.set(Some([to[2], to[3]]));
                Ok(())
            }), Box::new(|| Ok(())), Box::new(|| Ok(())));
            self.presented_split = None;
            self.pages.retain(|id, _| self.state.tabs.iter().any(|tab| &tab.id == id));
            self.discard_closed_tab_captures();
            self.sync_layout()?;
            Ok(())
        })();
        if let Err(error) = result {
            self.finish_split_resize();
            self.error(error);
            if let Err(error) = self.sync() { self.error(error); }
        }
    }
    fn finish_split_resize(&mut self) {
        // Invalidate any queued completion before dropping its frame/controller.
        self.split_exit = None;
        if let Some(handle) = &self.split_handle { handle.cancel(); }
        if let Some(handle) = &self.sidebar_handle { handle.cancel(); }
        // Consume the final dimensions before any ordinary layout can reapply
        // an older frame during a navigation or overlay transition.
        self.receive_split_resize();
        self.receive_sidebar_resize();
        self.sidebar_motion = false;
        let mut errors = vec![];
        for page in self.pages.values() {
            // A cancelled sidebar animation has cached presentation bounds;
            // commit those before dropping its surface or the HWND stays behind.
            if page.resize_surface.dragging() && !page.resize_surface.relocating() {
                if let Err(error) = page.split_pane().end_preview(false) { errors.push(error); }
            }
            page.resize_surface.end();
        }
        for error in errors { self.error(error); }
    }
    fn receive_sidebar_resize(&mut self) {
        let Some(update) = self.sidebar_handle.as_ref().and_then(|handle| handle.take_update()) else { return; };
        let c = update.config;
        if c.id != self.state.active_tab || c.other.as_ref() != self.state.active().and_then(|t| t.split_with.as_ref()) { return; }
        self.primary = c.primary;
        self.secondary = c.secondary;
        self.sidebar_rect = Some(c.handle);
        self.sidebar_expected_width = Some(c.width());
        self.live_resize = update.resizing;
        self.pending_layout.take();
        if let Some(ui) = &self.ui {
            if update.commit {
                // The native strip temporarily owns keyboard focus for Escape.
                // WebView2's old focus can be a foreign-thread child (or NULL);
                // restore the trusted controller and accessible separator.
                let _ = ui.focus();
                let _ = ui.evaluate_script("document.querySelector('.sidebar-resize-handle')?.focus({preventScroll:true})");
            }
        }
        if update.commit && self.state.sidebar_width != c.preferred {
            self.state.sidebar_width = c.preferred;
            self.save(); self.publish();
        }
        if let Some(error) = update.error { self.error(error); }
    }
    fn sync_layout(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.sync_layout_for(None)
    }
    fn sync_layout_for(&mut self, switched: Option<[&str; 2]>) -> Result<(), Box<dyn std::error::Error>> {
        self.reconcile_page_fullscreen()?;
        if self.reader.is_some() { self.publish_reader(); }
        self.sync_page_bounds_for(switched)?;
        if self.fullscreen_page.is_some() {
            self.raise_fullscreen_surface(self.page_menu.is_some())?;
            return Ok(());
        }
        // Stacking changes on page/overlay transitions, not on every drag frame.
        let watched = self.tab_preview.as_ref()
            .and_then(|(id, _)| self.preview_tabs(id)).unwrap_or_default();
        if let Some(ui) = &self.ui {
            unsafe {
                SetWindowPos(
                    ui.hwnd(),
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )?;
                if let Some(p) = self
                    .peek
                    .as_ref()
                    .filter(|p| p.shown.get())
                {
                    SetWindowPos(
                        p.page.view.hwnd(),
                        Some(HWND_TOP),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    )?;
                }
            }
        }
        if let Some(popup) = &self.popup {
            unsafe { SetWindowPos(popup.hwnd(), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?; }
        }
        if let Some(extension) = &self.extension_view {
            unsafe { SetWindowPos(extension.view.hwnd(), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?; }
        }
        for id in watched {
            if let Some(page) = self.pages.get(&id) {
                // Below the UI, including its new-tab surface; never over an active page.
                unsafe {
                    SetWindowPos(
                        page.view.hwnd(),
                        Some(HWND_BOTTOM),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    )?;
                }
            }
        }
        for render in self.preview_renders.values() {
            render.view.set_visible(true)?;
            unsafe { SetWindowPos(render.view.hwnd(), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?; }
        }
        Ok(())
    }
    fn can_switch_tabs(&self) -> bool {
        self.state.onboarding.completed && !self.overlay && !self.quit_pending
            && !self.downloads_open.get() && self.peek.is_none() && self.extension_popup.is_none()
            && self.extension_view.is_none() && self.permission_state["permissionPrompt"].is_null()
    }

    fn publish_tab_switcher(&self) {
        let switcher = self.tab_switcher.as_ref().map(|session| json!({
            "ids": session.ids,
            "selected": session.ids[session.index],
            "visible": session.show_at.is_none(),
        }));
        self.emit(json!({"type":"tabSwitcher","switcher":switcher}));
    }

    fn end_tab_switcher(&mut self) -> Option<TabSwitcher> {
        let session = self.tab_switcher.take()?;
        self.tab_switching.set(false);
        self.publish_tab_switcher();
        Some(session)
    }

    fn tab_switcher_input(&mut self, input: TabSwitcherInput) {
        match input {
            TabSwitcherInput::Cancel => { self.end_tab_switcher(); }
            TabSwitcherInput::Commit { id } => {
                let Some(session) = self.end_tab_switcher() else { return };
                let selected = id.as_ref().unwrap_or(&session.ids[session.index]);
                if self.can_switch_tabs() && session.ids[0] == self.state.active_tab
                    && selected != &self.state.active_tab && session.ids.contains(selected)
                    && self.state.tabs.iter().any(|tab| &tab.id == selected)
                {
                    self.command(Command::Activate { id: selected.clone() }, None);
                }
            }
            TabSwitcherInput::Step { reverse } => {
                if !self.can_switch_tabs() { return; }
                let session = self.tab_switcher.get_or_insert_with(|| {
                    let by_id: HashMap<_, _> = self.state.tabs.iter().map(|tab| (&tab.id, tab)).collect();
                    let mut ordered: Vec<_> = self.state.tabs.iter().collect();
                    ordered.sort_by_key(|tab| std::cmp::Reverse(tab.last_activated));
                    let recent = self.recent_tab_ids.borrow();
                    let mut seen = HashSet::new();
                    let ids = std::iter::once(&self.state.active_tab)
                        .chain(recent.iter()).chain(ordered.into_iter().map(|tab| &tab.id))
                        .filter_map(|id| {
                            let tab = by_id.get(id)?;
                            if !seen.insert(id) { return None; }
                            seen.extend(tab.split_with.iter());
                            Some(id.clone())
                        }).collect();
                    TabSwitcher { ids, index: 0, show_at: Some(Instant::now() + Duration::from_millis(120)) }
                });
                let count = session.ids.len();
                if count < 2 {
                    self.tab_switcher = None;
                    return;
                }
                session.index = if reverse { (session.index + count - 1) % count } else { (session.index + 1) % count };
                self.tab_switching.set(true);
                self.publish_tab_switcher();
            }
        }
    }

    fn set_workspace_hints(&mut self, visible: bool) {
        if self.workspace_hints_visible != visible {
            self.workspace_hints_visible = visible;
            self.emit(json!({"type":"workspaceHints","visible":visible}));
        }
    }

    fn advance_workspace_hints(&mut self, now: Instant) -> Option<Instant> {
        if !self.workspace_hint_tracking { return None; }
        // WebView2 can miss key-up across focus changes and does not report
        // every modifier. Check physical state only after observing Ctrl.
        let is_down = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| {
            unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
        };
        let foreground = unsafe { GetForegroundWindow() };
        self.workspace_hint_tracking = self.window_hwnd() == Some(foreground) && is_down(VK_CONTROL);
        self.set_workspace_hints(self.workspace_hint_tracking
            && ![VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(is_down));
        self.workspace_hint_tracking.then_some(now + Duration::from_millis(32))
    }

    fn advance_tab_switcher(&mut self, now: Instant) -> Option<Instant> {
        let session = self.tab_switcher.as_ref()?;
        if !self.can_switch_tabs() || session.ids[0] != self.state.active_tab {
            self.end_tab_switcher();
            return None;
        }
        // Focus can move from the page WebView to the popup while Ctrl is down.
        if unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } >= 0 {
            self.tab_switcher_input(TabSwitcherInput::Commit { id: None });
            return None;
        }
        if session.show_at.is_some_and(|due| now >= due) {
            if self.fullscreen_page.is_some() {
                if let Err(error) = self.restore_page_window(true).and_then(|_| self.sync_layout()) {
                    self.error(error);
                }
            }
            self.dismiss_tab_preview();
            self.refresh_visible_thumbnails();
            if let Some(session) = &mut self.tab_switcher { session.show_at = None; }
            self.publish_tab_switcher();
        }
        Some(now + Duration::from_millis(16))
    }

    fn shortcut(&mut self, key: String, shift: bool, source: isize) {
        if self.quit_pending { return; }
        if !self.state.onboarding.completed { return; }
        if key == "cancelMcp" {
            if self.codex_grant.as_ref().is_some_and(|g| g.displaying_activity() && self.page_with_handle(&g.tab, source).is_some()) {
                self.command(Command::CodexStopSharing, None);
            }
            return;
        }
        if key == crate::settings::COPY_SCREENSHOT_SHORTCUT {
            if !self.overlay {
                self.start_screenshot(Some(HWND(source as *mut _)), true);
            }
            return;
        }
        if key == crate::settings::SWAP_SPLIT_SHORTCUT {
            if !self.overlay && self.peek.is_none() && self.tab_switcher.is_none() && self.fullscreen_page.is_none() {
                if let Some((id, other)) = self.state.active().and_then(|tab| {
                    tab.split_with.as_ref().map(|other| (tab.id.clone(), other.clone()))
                }) {
                    self.command(Command::SwapSplit { id, other }, None);
                }
            }
            return;
        }
        if key == "readAloud" {
            self.toggle_read_aloud(None);
            return;
        }
        if self.fullscreen_page.is_some() {
            if let Err(error) = self.restore_page_window(true).and_then(|_| self.sync_layout()) {
                self.error(error);
            }
        }
        if let Some(index) = key.strip_prefix("space:").and_then(|i| i.parse::<usize>().ok()) {
            if let Some(space) = self.state.spaces.get(index) { self.command(Command::SwitchSpace { id: space.id.clone() }, None); }
            return;
        }
        match key.as_str() {
            "inPrivate" => self.command(Command::Window { action: key }, None),
            "address" | "new" | "desk" | "settings" | "historyOpen" | "downloads" | "downloadsEscape" => {
                if let Some(ui) = &self.ui {
                    let _ = ui.focus();
                }
                self.emit(json!({"type":"shortcut","action":key}));
            }
            "cycle" | "cyclePrevious" => {
                let ids = self.state.navigable_ids();
                if !ids.is_empty() {
                    let i = ids
                        .iter()
                        .position(|id| id == &self.state.active_tab)
                        .unwrap_or(0);
                    let next = if key == "cyclePrevious" || shift {
                        (i + ids.len() - 1) % ids.len()
                    } else {
                        (i + 1) % ids.len()
                    };
                    self.command(
                        Command::Activate {
                            id: ids[next].clone(),
                        },
                        None,
                    )
                }
            }
            "close" => self.command(Command::Close { id: None }, None),
            "restore" => self.command(Command::Restore { id: None }, None),
            "sidebar" => self.command(Command::Sidebar, None),
            "sidebarFocus" => self.command(Command::SidebarFocus, None),
            "reload" => self.command(Command::Reload { id: None }, None),
            "back" => self.command(Command::Back { id: None }, None),
            "forward" => self.command(Command::Forward { id: None }, None),
            "zoomIn" => self.command(Command::Zoom { action: "in".into() }, None),
            "zoomOut" => self.command(Command::Zoom { action: "out".into() }, None),
            "zoomReset" => self.command(Command::Zoom { action: "reset".into() }, None),
            "reader" => self.command(Command::Reader { id: None }, None),
            "readerEscape" => self.command(Command::ReaderClose, None),
            "find" => self.command(Command::FindOpen, None),
            "findEscape" => self.command(Command::FindClose, None),
            "printPage" => self.command(Command::PrintPage, None),
            "savePageAs" => self.command(Command::SavePageAs, None),
            "escape" => self.request_peek_close(),
            _ => {}
        }
    }
    fn publish_extensions(&mut self, items: Option<Vec<extensions::Item>>) {
        if let Some(items) = &items {
            let count = self.state.extension_pins.len();
            self.state.extension_pins.retain(|id| items.iter().any(|item| item.id == *id));
            if self.state.extension_pins.len() != count {
                self.save();
                self.publish();
            }
        }
        let removal = self.extension_popup.as_ref().and_then(|popup| {
            popup.removal.as_ref().map(|item| json!({ "ticket": popup.ticket.to_string(), "item": item }))
        });
        self.emit(json!({
            "type": "extensionsState",
            "extensions": {
                "items": items,
                "review": self.extension_candidate.as_ref().map(|extension| &extension.review),
                "removal": removal,
                "completion": self.extension_popup.as_ref().and_then(|popup| popup.completion.as_ref()),
                "busy": self.extension_preparation.is_some() || self.extension_progress.is_some(),
                "preview": self.extension_preview,
                "previewPending": self.extension_preparation.is_some() && self.extension_progress.is_none(),
                "progress": self.extension_progress,
                "popup": self.extension_popup.is_some(),
                "error": self.extension_error,
            }
        }));
    }

    fn close_extension_menu(&mut self) {
        self.extension_view.take();
        if self.popup_state.remove("extensionMenuAnchor").is_some_and(|anchor| !anchor.is_null()) {
            self.emit(json!({"type":"popupState","popup":{"extensionMenuAnchor":null}}));
        }
    }

    fn can_show_extension_view(&self, rect: Rect) -> bool {
        rect.valid() && rect.width > 0. && rect.height > 0.
            && !self.overlay && !self.quit_pending
            && self.fullscreen_page.is_none() && self.extension_popup.is_none()
    }

    fn extension_menu_tab(&self) -> Option<&str> {
        self.popup_state.get("extensionMenuAnchor")?.get("tabId")?.as_str()
    }

    fn open_extension_view(&mut self, id: &str, rect: Rect) -> Result<(), Box<dyn std::error::Error>> {
        self.extension_view.take();
        let page = self.extension_profile(|profile, root| profile.action_page(root, id))?;
        let active_url = self.extension_menu_tab()
            .filter(|id| self.state.visible_tab(id))
            .and_then(|id| self.pages.get(id))
            .map(|page| page.navigation.current.borrow().clone())
            .filter(|url| model::is_web(url));
        let window = self.window.as_ref().ok_or("窗口尚未就绪")?;
        // The initial WebView is hidden while measuring. Lay it out toward the
        // window interior so the toolbar anchor doesn't restrict the probe width.
        let bounds = self.bounds(Rect { x: 0., height: 470., width: 458., ..rect });
        let ticket = uuid::Uuid::new_v4();
        let proxy = self.proxy.clone();
        let view = crate::extension_view::build(
            browsing_webview(&mut self.context, self.web_environment.clone(), self.web_args.clone(), self.font_fingerprint_protection),
            window,
            &page.url,
            page.options.as_ref(),
            active_url.as_deref(),
            bounds,
            move |event| {
                let _ = proxy.send_event(Event::ExtensionView(ticket, event));
            },
        )?;
        self.remember_web_environment(&view)?;
        self.extension_view = Some(ExtensionView {
            ticket, view, clip: WindowClip::default(), fit_content: page.fit_content, ready: false,
            visible: false, size: None, next_measure: None,
        });
        Ok(())
    }

    fn measure_extension_view(&mut self) {
        let Some(extension) = self.extension_view.as_mut() else { return };
        let proxy = self.proxy.clone();
        let ticket = extension.ticket;
        extension.next_measure = None;
        if crate::extension_view::measure(&extension.view, move |event| {
            let _ = proxy.send_event(Event::ExtensionView(ticket, event));
        }).is_err() {
            let _ = self.proxy.send_event(Event::ExtensionView(ticket, crate::extension_view::Event::Measured(None)));
        }
    }

    fn update_extension_size(&mut self, size: Option<[u32; 2]>) {
        let Some(extension) = self.extension_view.as_mut() else { return };
        let size = size.or(extension.size);
        let changed = !extension.ready || extension.size != size;
        extension.size = size;
        extension.ready = true;
        if extension.fit_content {
            extension.next_measure = Some(Instant::now() + Duration::from_millis(200));
        }
        if changed {
            self.emit(json!({"type":"extensionView","phase":"ready","size":size}));
        }
    }

    fn resize_extension_view(&mut self, rect: Rect) {
        if !self.can_show_extension_view(rect) { return }
        let Some(window) = &self.window else { return };
        let scale = window.scale_factor();
        let bounds = self.bounds(rect);
        let Some(extension) = self.extension_view.as_mut() else { return };
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            extension.view.set_bounds(bounds)?;
            extension.clip.apply(extension.view.hwnd(), rect.corners, scale)?;
            if extension.ready && !extension.visible {
                unsafe { SetWindowPos(extension.view.hwnd(), Some(HWND_TOP), 0, 0, 0, 0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?; }
                extension.view.set_visible(true)?;
                extension.view.focus()?;
                extension.visible = true;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.extension_view.take();
            self.emit(json!({"type":"extensionView","phase":"error","message":error.to_string()}));
        }
    }

    fn emit_extensions(&mut self, items: Option<Vec<extensions::Item>>, error: Option<String>) {
        self.extension_error = error;
        self.publish_extensions(items);
    }

    fn start_extension_progress(&mut self, steps: &'static [extensions::Step]) {
        self.extension_progress = Some(extensions::Progress { steps, current: steps[0], percent: None });
        self.emit_extensions(None, None);
    }

    fn prepare_extension(
        &mut self,
        steps: &'static [extensions::Step],
        preview: impl FnOnce() -> Option<extensions::Preview> + Send + 'static,
        prepare: impl FnOnce(&FilePath, &mut dyn FnMut(extensions::Step, Option<u8>))
            -> Result<extensions::Prepared, String> + Send + 'static,
    ) {
        let request = uuid::Uuid::new_v4();
        self.extension_candidate = None;
        self.extension_preparation = Some(request);
        self.extension_preview = None;
        self.emit_extensions(None, None);
        let root = self.extensions_root.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            if proxy.send_event(Event::ExtensionPreparationStarted(request, steps, preview())).is_err() {
                return;
            }
            let mut last = (steps[0], None, Instant::now());
            let prepared = prepare(&root, &mut |step, percent| {
                if step == last.0 && (percent == last.1
                    || (last.1.is_some() && last.2.elapsed() < Duration::from_millis(60)))
                {
                    return;
                }
                last = (step, percent, Instant::now());
                let _ = proxy.send_event(Event::ExtensionProgress(request, step, percent));
            });
            let _ = proxy.send_event(Event::ExtensionPrepared(request, prepared));
        });
    }

    fn open_extension_popup(&mut self, removal: Option<extensions::Item>) {
        self.close_extension_menu();
        self.extension_popup = Some(ExtensionPopup { ticket: uuid::Uuid::new_v4(), removal, completion: None });
    }

    fn capture_extension_background(&self) {
        let Some(popup) = self.extension_popup.as_ref().map(|popup| popup.ticket) else { return };
        let Some(active) = self.state.active() else { return };
        for (id, rect) in std::iter::once((&active.id, self.primary))
            .chain(active.split_with.as_ref().zip(self.secondary))
        {
            let Some(page) = self.pages.get(id).filter(|page| page.visible.get()) else { continue };
            let proxy = self.proxy.clone();
            let _ = self.thumbnail_encoder.capture(&page.view, None, move |image| {
                if let Some(image) = image {
                    let _ = proxy.send_event(Event::ExtensionBackground(popup, rect, image));
                }
            });
        }
    }

    fn extension_profile<T>(
        &mut self,
        run: impl FnOnce(extensions::Profile, &FilePath) -> Result<T, Box<dyn std::error::Error>>,
    ) -> Result<T, Box<dyn std::error::Error>> {
        if let Some(page) = self.pages.values().next() {
            return run(extensions::Profile::new(&page.view)?, &self.extensions_root);
        }
        // Settings can be the only open tab. Use the browsing profile without
        // keeping an extra WebView that extensions would see as a tab.
        let window = self.window.as_ref().ok_or("窗口尚未就绪")?;
        let view = browsing_webview(&mut self.context, self.web_environment.clone(), self.web_args.clone(), self.font_fingerprint_protection)
            .with_url("about:blank")
            .with_visible(false)
            .with_focused(false)
            .build_as_child(window)?;
        self.remember_web_environment(&view)?;
        run(extensions::Profile::new(&view)?, &self.extensions_root)
    }

    fn extension_command(&mut self, command: Command) {
        if crate::inprivate::enabled() { return; }
        if self.extension_progress.is_some() && self.extension_preparation.is_none() { return; }
        if matches!(command, Command::DismissExtensionPopup) {
            if self.extension_popup.take().is_some() {
                self.extension_preparation = None;
                self.extension_progress = None;
                self.extension_preview = None;
                self.extension_candidate = None;
                self.emit_extensions(None, None);
            }
            return;
        }
        if self.extension_preparation.is_some() && !matches!(command, Command::ListExtensions) { return; }
        if let Some(popup) = &self.extension_popup {
            let allowed = match &command {
                Command::ListExtensions => true,
                Command::RemoveExtension { .. } => popup.removal.is_some(),
                Command::ReviewExtension { .. } => popup.removal.is_none() && popup.completion.is_none(),
                _ => false,
            };
            if !allowed { return; }
        }
        if matches!(command, Command::EnableExtension { .. }) {
            self.close_extension_menu();
        }
        let result = match command {
            Command::SetExtensionPinned { id, pinned } => {
                let result = self.set_extension_pinned(id, pinned);
                self.emit_extensions(None, result.err().map(|error| error.to_string()));
                return;
            }
            Command::ChooseExtension => {
                let owner = self.window.as_ref().and_then(|window| window.window_handle().ok())
                    .and_then(|handle| match handle.as_raw() {
                        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
                        _ => None,
                    });
                let Some(owner) = owner else {
                    self.emit_extensions(None, Some("无法打开扩展目录选择窗口".into()));
                    return;
                };
                self.extension_candidate = None;
                self.extension_preview = None;
                match extensions::choose_folder(owner, &self.state.settings.language) {
                    Ok(Some(path)) => {
                        self.open_extension_popup(None);
                        let preview_path = path.clone();
                        self.prepare_extension(
                            extensions::LOCAL_PREPARATION,
                            move || extensions::local_preview(&preview_path),
                            move |root, progress| {
                                extensions::prepare(root, &path, progress)
                                    .map_err(|error| format!("无法读取扩展目录：{error}"))
                            },
                        );
                        self.capture_extension_background();
                    }
                    result => {
                        self.emit_extensions(None, result.err().map(|error| format!("无法选择扩展目录：{error}")));
                    }
                }
                return;
            }
            Command::PrepareChromeStoreExtension { input } => {
                self.extension_preview = None;
                let Some(id) = chrome_store::input_id(&input) else {
                    self.emit_extensions(None, Some("请输入 Chrome 网上应用店的扩展详情链接或扩展 ID".into()));
                    return;
                };
                let runtime = match wry::webview_version() {
                    Ok(version) => version,
                    Err(_) => {
                        self.emit_extensions(None, Some("无法读取 WebView2 Runtime 版本".into()));
                        return;
                    }
                };
                self.open_extension_popup(None);
                let preview_id = id.clone();
                self.prepare_extension(
                    extensions::STORE_PREPARATION,
                    move || extensions::store_preview(&preview_id),
                    move |root, progress| {
                        extensions::prepare_store(root, &id, &runtime, progress)
                            .map_err(|error| format!("无法准备商店扩展：{error}"))
                    },
                );
                self.capture_extension_background();
                return;
            }
            Command::ListExtensions => {
                match self.extension_profile(|profile, root| profile.list(root)) {
                    Ok(items) => self.publish_extensions(Some(items)),
                    Err(error) if self.extension_popup.is_none() => {
                        self.emit_extensions(None, Some(format!("无法读取扩展列表：{error}")));
                    }
                    Err(_) => self.publish_extensions(None),
                }
                return;
            }
            Command::ReviewExtension { ticket, install } => {
                if !self.extension_candidate.as_ref().is_some_and(|candidate| candidate.matches(&ticket)) {
                    self.emit_extensions(None, Some("这次安装确认已失效，请重新选择目录".into()));
                    return;
                }
                if !install {
                    self.extension_candidate = None;
                    self.extension_popup = None;
                    self.emit_extensions(None, None);
                    return;
                }
                self.start_extension_progress(&[extensions::Step::Install]);
                let candidate = self.extension_candidate.take().unwrap();
                let identity = self.extension_popup.as_ref().map(|_| candidate.identity());
                let result = self.extension_profile(|profile, root| {
                    profile.install(root, candidate)?;
                    profile.list(root)
                });
                if result.is_ok() {
                    if let Some(popup) = self.extension_popup.as_mut() {
                        popup.completion = identity.map(|item| extensions::Completion::Install { item });
                    }
                }
                result
            }
            Command::EnableExtension { id, enabled } => {
                self.start_extension_progress(if enabled { &[extensions::Step::Enable] } else { &[extensions::Step::Disable] });
                self.extension_profile(|profile, root| {
                    profile.enable(root, &id, enabled)?;
                    profile.list(root)
                })
            }
            Command::RequestExtensionRemoval { id } => {
                if self.extension_popup.is_some() || self.extension_candidate.is_some() || self.quit_pending {
                    return;
                }
                let item = self.extension_profile(|profile, root| {
                    profile.list(root)?.into_iter().find(|item| item.id == id)
                        .ok_or_else(|| "未找到已安装的扩展".into())
                });
                match item {
                    Ok(item) => {
                        self.open_extension_popup(Some(item));
                        self.emit_extensions(None, None);
                        self.capture_extension_background();
                    }
                    Err(error) => self.emit_extensions(None, Some(error.to_string())),
                }
                return;
            }
            Command::RemoveExtension { ticket } => {
                let Ok(ticket) = uuid::Uuid::parse_str(&ticket) else { return };
                let Some(id) = self.extension_popup.as_ref()
                    .filter(|popup| popup.ticket == ticket && self.extension_error.is_none())
                    .and_then(|popup| popup.removal.as_ref())
                    .map(|item| item.id.clone()) else { return };
                self.start_extension_progress(&[extensions::Step::Remove]);
                let result = self.extension_profile(|profile, root| {
                    let removed = profile.remove(root, &id);
                    Ok((profile.list(root)?, removed.err()))
                });
                self.extension_progress = None;
                match result {
                    Ok((items, error)) => {
                        if error.is_none() {
                            if let Some(popup) = self.extension_popup.as_mut() {
                                if let Some(item) = popup.removal.take() {
                                    popup.completion = Some(extensions::Completion::Remove {
                                        item: item.into_identity(),
                                    });
                                }
                            }
                        }
                        self.emit_extensions(Some(items), error.map(|error| error.to_string()));
                    }
                    Err(error) => self.emit_extensions(None, Some(format!("卸载扩展失败：{error}"))),
                }
                return;
            }
            _ => return,
        };
        self.extension_progress = None;
        match result {
            Ok(items) => self.emit_extensions(Some(items), None),
            Err(error) => self.emit_extensions(None, Some(format!("扩展操作失败：{error}"))),
        }
    }

    fn set_extension_pinned(&mut self, id: String, pinned: bool) -> Result<(), Box<dyn std::error::Error>> {
        let position = self.state.extension_pins.iter().position(|entry| *entry == id);
        match (pinned, position) {
            (true, None) => {
                if self.state.extension_pins.len() >= extensions::MAX_PINNED {
                    return Err("最多固定 4 个扩展".into());
                }
                self.extension_profile(|profile, root| profile.enabled_package(root, &id))?;
                self.state.extension_pins.push(id);
            }
            (false, Some(position)) => { self.state.extension_pins.remove(position); }
            _ => return Ok(()),
        }
        self.save();
        self.publish();
        Ok(())
    }

    fn agent_browser(
        &mut self,
        command: BrowserCommand,
        event_loop: &ActiveEventLoop,
    ) -> Result<serde_json::Value, &'static str> {
        match command {
            BrowserCommand::List { offset } => {
                let total = self.state.tabs.len();
                let start = offset.min(total);
                let end = (start + AGENT_TAB_PAGE_SIZE).min(total);
                let tabs: Vec<_> = self.state.tabs[start..end]
                    .iter()
                    .map(|tab| {
                        let title = tab.custom_title.as_deref().unwrap_or(&tab.title);
                        let url = (tab.url.len() <= agent_bridge::MAX_URL_BYTES
                            && !tab.url.chars().any(char::is_control))
                        .then_some(tab.url.as_str());
                        json!({
                            "id": tab.id,
                            "spaceId": tab.space_id,
                            "title": title.chars().take(512).collect::<String>(),
                            "url": url,
                            "loading": tab.loading,
                        })
                    })
                    .collect();
                Ok(json!({
                    "tabs": tabs,
                    "activeTab": self.state.active_tab,
                    "activeSpace": self.state.active_space,
                    "nextOffset": (end < total).then_some(end),
                }))
            }
            BrowserCommand::Open { url } => {
                let url = agent_bridge::web_url(&url).ok_or("invalid_url")?;
                if self.state.tabs.len() >= model::MAX_TABS {
                    return Err("tab_limit");
                }
                let previous = self.state.active_tab.clone();
                self.command(Command::New { url }, Some(event_loop));
                if self.state.active_tab == previous {
                    return Err("tab_busy");
                }
                Ok(json!({"id": self.state.active_tab}))
            }
            BrowserCommand::Navigate { id, url } => {
                let url = agent_bridge::web_url(&url).ok_or("invalid_url")?;
                let tab = self.state.tabs.iter().find(|tab| tab.id == id).ok_or("tab_not_found")?;
                let visible = self.state.visible_tab(&id);
                let page = self.pages.get(&id);
                let deferred = !visible && page.is_none();
                if tab.url != url {
                    if let Some(page) = page {
                        if page.sleep_pending.get() {
                            return Err("tab_busy");
                        }
                        if page.sleeping.get() {
                            if !page.wake() { return Err("tab_busy"); }
                            self.emit(json!({"type": "sleep", "id": id, "asleep": false}));
                        }
                        self.sleep_queue.retain(|queued| queued != &id);
                    }
                    let command = if visible {
                        Command::Navigate { id: Some(id.clone()), url }
                    } else {
                        Command::NavigateBackgroundTab { id: id.clone(), url }
                    };
                    self.command(command, Some(event_loop));
                }
                Ok(json!({"id": id, "deferred": deferred}))
            }
            BrowserCommand::Activate { id } => {
                if !self.state.tabs.iter().any(|tab| tab.id == id) {
                    return Err("tab_not_found");
                }
                self.command(Command::Activate { id: id.clone() }, Some(event_loop));
                Ok(json!({"id": id, "activeTab": self.state.active_tab}))
            }
            BrowserCommand::Close { id } => {
                if !self.state.tabs.iter().any(|tab| tab.id == id) {
                    return Err("tab_not_found");
                }
                self.command(Command::Close { id: Some(id.clone()) }, Some(event_loop));
                Ok(json!({"id": id, "activeTab": self.state.active_tab}))
            }
            BrowserCommand::Back { id } => self.agent_history(&id, HistoryAction::Back),
            BrowserCommand::Forward { id } => self.agent_history(&id, HistoryAction::Forward),
            BrowserCommand::Reload { id } => self.agent_history(&id, HistoryAction::Reload),
        }
    }

    fn agent_visible_tab(&self, id: &str) -> Result<&Tab, &'static str> {
        let tab = self.state.tabs.iter().find(|tab| tab.id == id).ok_or("tab_not_found")?;
        if !self.state.visible_tab(id) || self.overlay || self.peek.is_some()
            || self.fullscreen_page.as_ref().is_some_and(|(active, _)| active != id)
        {
            return Err("tab_not_visible");
        }
        Ok(tab)
    }

    fn history_page(&mut self, id: Option<&str>) -> Option<&Page> {
        if id.is_some_and(|id| !self.state.visible_tab(id)) {
            return None;
        }
        let peek = id.is_none() && self.peek.is_some();
        let on_target = |tab: &str| id.is_none_or(|id| id == tab);
        if !peek && (self.reader.as_ref().is_some_and(|r| on_target(&r.id))
            || self.reader_request.as_ref().is_some_and(|r| on_target(&r.0)))
        {
            self.close_reader();
            if let Err(error) = self.sync() { self.error(error); }
        }
        match id {
            Some(id) => self.pages.get(id),
            None => self.current_page(),
        }
    }

    fn agent_history(&mut self, id: &str, action: HistoryAction) -> Result<serde_json::Value, &'static str> {
        self.agent_visible_tab(id)?;
        let page = self.history_page(Some(id)).ok_or("page_unavailable")?;
        if !action.available(&page.view).map_err(|_| "navigation_rejected")? {
            return Err("history_unavailable");
        }
        action.navigate(page).map_err(|_| "navigation_rejected")?;
        Ok(json!({"id": id}))
    }

    fn agent_page_target(&self, id: &str) -> Result<(&Page, String), &'static str> {
        let tab = self.agent_visible_tab(id)?;
        let (page, url) = self.agent_page_document(tab)?;
        if !page.visible.get() {
            return Err("tab_not_visible");
        }
        Ok((page, url))
    }

    fn agent_page_document(&self, tab: &Tab) -> Result<(&Page, String), &'static str> {
        if !model::is_web(&tab.url) || self.reader.as_ref().is_some_and(|reader| reader.id == tab.id) {
            return Err("page_unavailable");
        }
        let page = self.pages.get(&tab.id).ok_or("page_not_ready")?;
        if page.error_page.is_failed() {
            return Err("page_unavailable");
        }
        let url = page.view.url().map_err(|_| "page_not_ready")?;
        if tab.loading || url != tab.url {
            return Err("page_not_ready");
        }
        if agent_bridge::web_url(&url).is_none() {
            return Err("page_unavailable");
        }
        Ok((page, url))
    }

    fn publish_codex(&self) {
        let id = self.codex_grant.as_ref().map(|grant| &grant.tab);
        self.emit(json!({"type":"codexSharing", "id":id}));
    }

    fn stop_codex_share(&mut self) {
        if let Some(grant) = self.codex_grant.take() {
            if let Some(page) = self.pages.get(&grant.tab) {
                crate::agent_page::hide_activity(&page.view, grant.scope);
            }
            self.publish_codex();
        }
    }

    fn reconcile_codex_share(&mut self) {
        if self.cancelled_mcp_tab.as_ref() != Some(&self.state.active_tab) {
            self.cancelled_mcp_tab = None;
        }
        if self.codex_grant.as_ref().is_some_and(|grant| {
            self.quit_pending || self.updating || !self.state.onboarding.completed
                || self.state.active().is_none_or(|tab| {
                    let access = self.state.settings.codex_access.for_url(&tab.url);
                    access == SiteAccess::Blocked || grant.automatic != (access == SiteAccess::Automatic)
                        || !grant.allows(&tab.id, &tab.url)
                })
        }) {
            self.stop_codex_share();
        }
    }

    fn ensure_codex_listener(&mut self) -> bool {
        if crate::inprivate::enabled() { return false; }
        if self.codex_listener.is_none() {
            let proxy = self.proxy.clone();
            match crate::codex_mcp::Listener::start(&self.codex_profile, move |request| {
                proxy.send_event(Event::Codex(request)).is_ok()
            }) {
                Ok(listener) => self.codex_listener = Some(listener),
                Err(error) => {
                    self.error(format!("无法启动 MCP 连接：{error}"));
                    return false;
                }
            }
        }
        true
    }

    fn apply_codex_access(&mut self) {
        self.reconcile_codex_share();
        // Existing stdio clients rediscover this endpoint after each browser restart.
        self.ensure_codex_listener();
    }

    fn share_with_codex(&mut self, id: String, expected_url: &str) {
        if !self.ready || !self.state.onboarding.completed || self.quit_pending || self.updating
            || self.state.active_tab != id
        {
            return;
        }
        let Some(tab) = self.state.active() else { return; };
        let Ok((_, url)) = self.agent_page_document(tab) else {
            self.toast("请等待网页加载，再与 MCP 共享", None);
            return;
        };
        if url != expected_url { return; }
        match self.state.settings.codex_access.for_url(&url) {
            SiteAccess::Blocked => {
                self.toast("AI Agent 设置已禁止 MCP 访问此网站。", None);
                return;
            }
            SiteAccess::Automatic => {
                self.ensure_codex_listener();
                return;
            }
            SiteAccess::Manual => {}
        }
        let Some(grant) = crate::codex_mcp::Grant::new(id, &url, false) else { return; };
        if !self.ensure_codex_listener() { return; }
        self.cancelled_mcp_tab = None;
        self.codex_grant = Some(grant);
        self.publish_codex();
    }

    fn codex_open_tab(
        &mut self,
        url: String,
        activity: agent_bridge::Activity,
        event_loop: &ActiveEventLoop,
    ) -> Result<serde_json::Value, &'static str> {
        if self.cancelled_mcp_tab.as_ref() == Some(&self.state.active_tab) {
            return Err("agent_cancelled");
        }
        let url = agent_bridge::web_url(&url).ok_or("invalid_url")?;
        if self.state.settings.codex_access.for_url(&url) == SiteAccess::Blocked {
            return Err("site_blocked");
        }
        if !self.can_switch_tabs() || self.tab_switcher.is_some() || self.fullscreen_page.is_some() {
            return Err("tab_busy");
        }
        // Normal tab activation revokes the old grant. Only codex_target may
        // authorize the destination, using the actual document after redirects.
        let opened = self.agent_browser(BrowserCommand::Open { url }, event_loop)?;
        self.toast(&format!("{} · {}", activity.agent, activity.action), None);
        Ok(opened)
    }

    fn minimized_mcp_tab(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.is_minimized() == Some(true))
            && self.state.active().is_some_and(|tab| {
                match self.state.settings.codex_access.for_url(&tab.url) {
                    SiteAccess::Blocked => false,
                    SiteAccess::Automatic => true,
                    SiteAccess::Manual => self.codex_grant.as_ref()
                        .is_some_and(|grant| grant.allows(&tab.id, &tab.url)),
                }
            })
    }

    fn codex_target(&mut self, id: &str, activity: agent_bridge::Activity) -> Result<(&Page, String, crate::agent_page::McpAccess), &'static str> {
        self.reconcile_codex_share();
        let tab = self.state.active().filter(|tab| tab.id == id).ok_or("tab_not_shared")?.clone();
        let access = self.state.settings.codex_access.for_url(&tab.url);
        if access == SiteAccess::Blocked { return Err("site_blocked"); }
        if access != SiteAccess::Automatic && self.codex_grant.is_none() {
            return Err("tab_not_shared");
        }
        if self.cancelled_mcp_tab.as_deref() == Some(id) { return Err("agent_cancelled"); }
        self.ensure_codex_tab_loaded(&tab)?;
        if self.codex_grant.is_none() {
            let (_, url) = self.agent_page_target(id)?;
            self.codex_grant = crate::codex_mcp::Grant::new(id.to_owned(), &url, true);
            self.publish_codex();
        }
        let (page, url) = self.agent_page_target(id)?;
        let grant = self.codex_grant.as_ref().ok_or("tab_not_shared")?;
        if !grant.allows(id, &url) { return Err("tab_not_shared"); }
        self.emit(json!({"type":"codexActivity","id":id}));
        Ok((page, url, grant.access(self.minimized_mcp_tab(), activity, &self.state.settings)))
    }

    fn ensure_codex_tab_loaded(&mut self, tab: &Tab) -> Result<(), &'static str> {
        if self.pages.contains_key(&tab.id) {
            return Ok(());
        }
        if !self.state.visible_tab(&tab.id) || self.overlay || self.peek.is_some()
            || self.fullscreen_page.as_ref().is_some_and(|(active, _)| active != &tab.id)
            || !model::is_tab_page(&tab.url)
        {
            return Err("tab_not_visible");
        }
        let page = self.build_page(tab).map_err(|_| "page_unavailable")?;
        self.pages.insert(tab.id.clone(), page);
        self.sync_layout().map_err(|_| "page_unavailable")
    }

    fn command(&mut self, mut c: Command, event_loop: Option<&ActiveEventLoop>) {
        if crate::inprivate::enabled() && crate::inprivate::blocked(&c) { return; }
        if let Command::ResizeAppearance { appearance } = &c {
            if appearance.angle.is_finite() {
                self.resize_appearance = *appearance;
                for page in self.pages.values().chain(self.peek.iter().map(|p| &p.page)) {
                    page.resize_surface.set_appearance(*appearance);
                }
                if let Some(reader) = &self.reader {
                    if let Some(page) = self.pages.get(&reader.id) {
                        let _ = page.view.evaluate_script(&format!("document.documentElement.dataset.reduceMotion='{}'", appearance.reduce_motion));
                    }
                }
            }
            return;
        }
        if self.import_busy && matches!(c, Command::OnboardingOpen | Command::OnboardingBack { .. } | Command::OnboardingAdvance { .. }) {
            self.error("正在导入，请稍候"); return;
        }
        if matches!(c, Command::ImportScan | Command::ImportRun { .. } | Command::ImportPasswords | Command::OpenEdgePasswords) {
            if self.import_busy { self.error("正在导入或检查，请稍候"); return; }
            if !self.state.onboarding.completed && self.state.onboarding.step != crate::onboarding::Step::Bring { return; }
            match c {
                Command::ImportScan => {
                    self.import_busy = true;
                    self.emit(json!({"type":"importState","importBusy":true}));
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || { let _ = proxy.send_event(Event::ImportSources(crate::import::detect())); });
                }
                Command::ImportRun { request } => {
                    let unique: std::collections::HashSet<_> = request.sources.iter().collect();
                    let sources: Vec<_> = request.sources.iter().filter_map(|id| self.import_sources.iter().find(|s| &s.id == id).cloned()).collect();
                    if sources.is_empty() || sources.len() > 20 || unique.len() != sources.len() || request.sources.len() != sources.len() || (!request.bookmarks && !request.history) { self.error("请选择有效的浏览器和数据类型"); return; }
                    self.import_busy = true;
                    self.emit(json!({"type":"importState","importBusy":true}));
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || { let batches = sources.iter().map(|source| crate::import::read_browser(source, &request)).collect(); let _ = proxy.send_event(Event::ImportRead(batches)); });
                }
                Command::OpenEdgePasswords => {
                    if !crate::passwords::open_edge_passwords() {
                        self.error("无法打开 Edge，请在 Edge 菜单中选择“密码”。");
                    }
                }
                Command::ImportPasswords => {
                    let owner = self.window.as_ref().and_then(|w| w.window_handle().ok()).and_then(|handle| match handle.as_raw() { RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)), _ => None });
                    match crate::passwords::choose_csv(owner, &self.state.settings.language) {
                        Ok(Some(path)) => {
                            self.import_busy = true;
                            self.emit(json!({"type":"importState","importBusy":true}));
                            let proxy = self.proxy.clone();
                            std::thread::spawn(move || { let _ = proxy.send_event(Event::ImportRead(vec![crate::import::read_csv(&path)])); });
                        }
                        Ok(None) => self.emit(json!({"type":"importState","importBusy":false})),
                        Err(e) => self.error(e),
                    }
                }
                _ => {},
            }
            return;
        }
        if matches!(c, Command::OnboardingOpen | Command::OnboardingBack { .. } | Command::OnboardingAdvance { .. }) {
            if matches!(c, Command::OnboardingOpen) {
                self.finish_split_resize(); self.dismiss_tab_preview(); self.close_peek(); self.close_find(true);
                self.overlay = false;
                self.tab_drag_cutouts = [None; 2];
            }
            let make_default = matches!(c, Command::OnboardingAdvance { step: crate::onboarding::Step::Ready, make_default: true, .. });
            if let Err(e) = self.state.apply(&c) { self.error(e); return; }
            if matches!(c, Command::OnboardingAdvance { step: crate::onboarding::Step::Ready, .. }) {
                // Wait for the browser surface to report its new bounds after the greeting.
                self.pending_layout.take();
                self.primary = Rect::default();
                self.secondary = None;
                self.sidebar_rect = None;
            }
            self.open_external_urls(event_loop);
            self.save(); self.publish();
            if let Err(e) = self.sync() { self.error(e); }
            if let Some(ui) = &self.ui { let _ = ui.focus(); }
            // Windows owns the final choice. Opening Settings never claims that
            // Rove has become the default browser.
            if make_default { self.command(Command::SystemSettings, event_loop); }
            return;
        }
        let onboarding_edit = match &c {
            Command::UpdateSpace { id, .. } => self.state.onboarding.step == crate::onboarding::Step::Spaces && id == &self.state.active_space,
            Command::Theme => self.state.onboarding.step == crate::onboarding::Step::Spaces,
            Command::UpdateSettings { .. } => matches!(self.state.onboarding.step, crate::onboarding::Step::Tabs | crate::onboarding::Step::Search),
            _ => false,
        };
        if !self.state.onboarding.completed && !onboarding_edit && !matches!(c,
            Command::Ready | Command::Presented | Command::Window { .. } | Command::QuitResponse { .. } | Command::WindowChrome { .. }
            | Command::Layout { .. } | Command::Glass { .. } | Command::PopupReady
            | Command::PopupState { .. } | Command::PopupLayer { .. } | Command::Overlay { .. }
        ) { return; }
        if let Command::PrepareChromeStoreTab { id, expected_url } = &c {
            if self.extension_preparation.is_some() || self.extension_progress.is_some()
                || self.extension_popup.is_some() || self.quit_pending
            {
                return;
            }
            let extension_id = self.state.active()
                .filter(|tab| &tab.id == id || tab.split_with.as_ref() == Some(id))
                .and_then(|_| self.pages.get(id))
                .and_then(|page| {
                    let current = page.navigation.current.borrow();
                    if expected_url.as_ref().is_some_and(|url| url != &*current) {
                        return None;
                    }
                    chrome_store::detail_id(&url::Url::parse(&current).ok()?).map(str::to_owned)
                });
            if let Some(input) = extension_id {
                self.extension_command(Command::PrepareChromeStoreExtension { input });
            } else if expected_url.is_none() {
                self.error("当前标签页不是 Chrome 网上应用店的扩展详情页");
            }
            return;
        }
        if matches!(c, Command::ListExtensions | Command::SetExtensionPinned { .. } | Command::ChooseExtension | Command::PrepareChromeStoreExtension { .. } | Command::ReviewExtension { .. } | Command::DismissExtensionPopup
            | Command::EnableExtension { .. } | Command::RequestExtensionRemoval { .. } | Command::RemoveExtension { .. }) {
            self.extension_command(c);
            return;
        }
        if let Command::UpdateSettings { settings } = &mut c {
            if self.updating {
                settings.update_channel.clone_from(&self.state.settings.update_channel);
                settings.preview_update_source = self.state.settings.preview_update_source;
                settings.canary_update_source = self.state.settings.canary_update_source;
            }
        }
        // A tab or split change ends find so it never highlights a hidden page.
        if self.find_open.get()
            && matches!(
                c,
                Command::New { .. }
                    | Command::OpenAfter { .. }
                    | Command::OpenExtensionTab { .. }
                    | Command::Activate { .. }
                    | Command::OpenBookmark { .. }
                    | Command::Navigate { .. }
                    | Command::Close { .. }
                        | Command::CloseOthers { .. }
                        | Command::CloseBelow { .. }
                    | Command::SwitchSpace { .. }
                    | Command::CreateSpace { .. }
                    | Command::Restore { .. }
                    | Command::Move { .. }
                    | Command::PlaceTab { .. }
                    | Command::OpenSettings { .. } | Command::OpenHistory
                    | Command::Split { .. }
                    | Command::SwapSplit { .. }
                    | Command::Unsplit { .. }
                    | Command::PeekOpen { .. }
                    | Command::PeekClose
                    | Command::PeekPromote
                    | Command::PeekSplit { .. }
            )
        {
            self.close_find(true);
        }
        if matches!(c, Command::OpenSettings { .. } | Command::OpenHistory) { self.close_peek(); }
        if matches!(c,
            Command::New { .. } | Command::OpenAfter { .. } | Command::OpenExtensionTab { .. }
            | Command::Activate { .. } | Command::OpenBookmark { .. } | Command::Navigate { .. }
            | Command::Close { .. } | Command::CloseOthers { .. } | Command::CloseBelow { .. }
            | Command::SwitchSpace { .. } | Command::CreateSpace { .. } | Command::Restore { .. } | Command::Move { .. }
            | Command::PlaceTab { .. }
            | Command::OpenSettings { .. } | Command::OpenHistory | Command::Split { .. } | Command::SwapSplit { .. } | Command::Unsplit { .. }
        ) {
            self.close_extension_menu();
        }
        // The page behind a switch may already exist with its own zoom; the
        // UI only learns a factor from an event, so send the shown page's zoom.
        let zoom_after_transition = matches!(
            c,
            Command::Activate { .. }
                | Command::New { .. }
                | Command::OpenAfter { .. }
                | Command::OpenExtensionTab { .. }
                | Command::Navigate { .. }
                | Command::OpenBookmark { .. }
                | Command::Restore { .. }
                | Command::OpenHistory
                | Command::SwitchSpace { .. }
                | Command::Close { .. }
                        | Command::CloseOthers { .. }
                        | Command::CloseBelow { .. }
                | Command::Split { .. }
                | Command::Unsplit { .. }
        );
        let warm_switch = match &c {
            Command::Activate { id } => self.warm_switch_from(id),
            _ => None,
        };
        let reopen_history = matches!(c, Command::OpenHistory);
        let focus_after_transition = self.peek.is_some()
            && matches!(
                c,
                Command::New { .. }
                    | Command::OpenAfter { .. }
                    | Command::OpenExtensionTab { .. }
                    | Command::Activate { .. }
                    | Command::OpenBookmark { .. }
                    | Command::Close { .. }
                        | Command::CloseOthers { .. }
                        | Command::CloseBelow { .. }
                    | Command::SwitchSpace { .. }
                    | Command::CreateSpace { .. }
                    | Command::Restore { .. }
                    | Command::Move { .. }
                    | Command::PlaceTab { .. }
            );
        match c {
            Command::CodexShareTab { id, url } => {
                self.share_with_codex(id, &url);
                return;
            }
            Command::CodexStopSharing => {
                // An agent must not undo cancellation by switching tabs itself.
                if self.codex_grant.is_some() {
                    self.cancelled_mcp_tab = Some(self.state.active_tab.clone());
                }
                self.stop_codex_share();
                return;
            }
            Command::UpdateCodexAccess { .. } => {
                if let Err(error) = self.state.apply(&c) { self.error(error); return; }
                self.live_settings.borrow_mut().codex_access = self.state.settings.codex_access.clone();
                self.apply_codex_access();
                self.save();
                self.publish();
                return;
            }
            Command::McpCopyConfig { format } => {
                let Some(owner) = self.window_hwnd() else { return };
                let result = crate::codex_mcp::config(&self.codex_profile, format).map_err(|error| error.to_string())
                    .and_then(|config| crate::clipboard::write_text(owner, &config).map_err(|error| error.to_string()));
                match result {
                    Ok(()) if matches!(format, model::McpConfigFormat::Prompt) => self.toast("已复制连接提示词，粘贴给 Agent 即可", None),
                    Ok(()) => self.toast("已复制 Rove MCP 配置", None),
                    Err(error) => self.error(format!("无法复制 Rove MCP 配置：{error}")),
                }
                return;
            }
            Command::TabSwitcher { input } => {
                self.tab_switcher_input(input);
                return;
            }
            Command::UpdateCancel => {
                // Once installation starts the verified package belongs to the installer.
                if self.updating && self.update_task.is_none() { return; }
                if let Some(task) = self.update_task.take() { task.cancel(); }
                self.updating = false;
                self.update_offer = None;
                self.downloaded_update = None;
                let channel = crate::updates::Channel::parse(&self.state.settings.update_channel);
                self.publish_update(crate::updates::Report::new(channel, "idle", ""));
                return;
            }
            Command::UpdateCheck => {
                if self.updating { return; }
                if let Some(update) = &self.downloaded_update {
                    self.publish_update(update.report.clone());
                    return;
                }
                self.update_offer = None;
                let task = UpdateTask::default();
                self.update_task = Some(task.clone());
                self.updating = true;
                let channel = crate::updates::Channel::parse(&self.state.settings.update_channel);
                let source = self.state.settings.update_source();
                self.publish_update(crate::updates::Report::new(channel, "checking", "正在检查更新…"));
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let _ = proxy.send_event(Event::UpdateChecked(task.clone(), crate::updates::check(channel, source, &task)));
                });
                return;
            }
            Command::UpdateOpenDrive { offer_id } => {
                if self.updating { return; }
                let channel = crate::updates::Channel::parse(&self.state.settings.update_channel);
                let source = self.state.settings.update_source();
                let Some(url) = self.update_offer.as_ref()
                    .filter(|offer| offer.id == offer_id && offer.channel == channel && offer.source == source)
                    .and_then(|offer| offer.drive_url()) else { return; };
                let url = HSTRING::from(url);
                let result = unsafe { ShellExecuteW(None, windows::core::w!("open"), &url, None, None, SW_SHOWNORMAL) };
                if result.0 as isize <= 32 { self.error("无法打开 Google Drive 下载页面。"); }
                return;
            }
            Command::UpdateInstall { offer_id } => {
                if self.updating { return; }
                let channel = crate::updates::Channel::parse(&self.state.settings.update_channel);
                // A confirmation applies only to the exact verified download.
                if !self.update_offer.as_ref().is_some_and(|offer| offer.id == offer_id && offer.channel == channel && offer.source == self.state.settings.update_source()) {
                    return;
                }
                let Some(update) = self.downloaded_update.take() else { return; };
                self.updating = true;
                let mut report = update.report.clone();
                report.phase = "installing";
                report.message = "正在准备安装更新。".into();
                self.publish_update(report);
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let result = update.prepare(|report| {
                        let _ = proxy.send_event(Event::UpdateProgress(report));
                    });
                    let _ = proxy.send_event(Event::UpdatePrepared(result));
                });
                return;
            }
            Command::SystemSettings => {
                if let Err(e) = crate::default_browser::open_settings() { self.error(e); }
                self.publish_default_browser();
                return;
            }
            Command::DefaultBrowserStatus => {
                self.publish_default_browser();
                return;
            }
            Command::ClearBrowsingData { kind, kinds, request_id } => {
                self.clear_browsing_data(kind.into_iter().chain(kinds), request_id);
                return;
            }
            Command::TabPreview { id, rect, ticket } => {
                let valid = id.as_ref().zip(rect).filter(|(id, r)| {
                    r.valid()
                        && r.width >= 1.
                        && r.width <= 320.
                        && r.height >= 1.
                        && r.height <= 400.
                        && self.preview_tabs(id).is_some()
                });
                if let Some((id, rect)) = valid {
                    let id = id.clone();
                    self.tab_preview = Some((id.clone(), rect));
                    self.emit(json!({"type":"tabPreviewPresented","ticket":ticket}));
                    if let Err(e) = self.ensure_preview_renders(&id) { self.error(e); self.dismiss_tab_preview(); }
                } else {
                    self.tab_preview = None;
                    self.clear_preview_renders();
                    if let Err(e) = self.sync_layout() { self.error(e); }
                    self.emit(json!({"type":"tabPreviewHidden","ticket":ticket}));
                }
                return;
            }
            Command::TabPreviewRefresh { id } => {
                if self
                    .tab_preview
                    .as_ref()
                    .is_some_and(|(current, _)| current == &id)
                {
                    if let Some(ids) = self.preview_tabs(&id) {
                        for id in ids {
                            if let Some(page) = self.pages.get_mut(&id)
                                .filter(|_| !self.tab_captures.contains(&id))
                            {
                                page.thumbnail_version += 1;
                                page.thumbnail_attempt = None;
                            }
                        }
                        let now = Instant::now();
                        for (id, render) in &mut self.preview_renders {
                            if !render.loading && !self.preview_captures.contains(id) {
                                render.next_capture.get_or_insert(now);
                            }
                        }
                        self.capture_ready_previews(now);
                        self.pump_thumbnails();
                    }
                }
                return;
            }
            Command::Thumbnails => {
                self.emit(json!({"type":"thumbnails","images":self.thumbnails.images()}));
                self.refresh_visible_thumbnails();
                return;
            }
            Command::WindowChrome {
                maximize,
                web_caption,
                caption_presentation,
                reduce_motion,
                disable_hover_motion,
                drag_regions,
                viewport_width,
                anchor_left,
                background,
                hover,
                foreground,
            } => {
                if let (Some(caption), Some(window)) = (&self.caption, &self.window) {
                    if web_caption {
                        if let Err(e) = caption.suspend_controls(window.scale_factor()) {
                            self.error(e);
                        }
                        return;
                    }
                    caption.set_drag_regions(&drag_regions);
                    caption.set_motion_preferences(reduce_motion, disable_hover_motion);
                    caption.set_presentation(caption_presentation);
                    if let Err(e) = caption.update(
                        maximize,
                        viewport_width,
                        anchor_left,
                        background,
                        hover,
                        foreground,
                        window.scale_factor(),
                    ) {
                        self.error(e);
                    }
                }
                return;
            }
            Command::Glass { enabled } => {
                self.glass = enabled;
                if let Err(e) = self.apply_glass() {
                    self.error(e);
                }
                return;
            }
            Command::PeekOpen { url, origin } => {
                self.dismiss_tab_preview();
                if let Err(e) = self.open_peek(&url, origin) {
                    self.error(e)
                }
                return;
            }
            Command::PeekClose => {
                self.request_peek_close();
                return;
            }
            Command::PeekMotionStart { id, ticket } => {
                if let Some(p) = self.peek.as_mut().filter(|p| {
                    p.tab.id == id
                        && p.ticket == ticket
                        && (p.phase == PeekPhase::Opening || p.surface_sent)
                }) {
                    p.moving = true;
                    if let Err(e) = self.sync() {
                        self.error(e)
                    }
                    if let Some(popup) = &self.popup {
                        let _ = popup.focus();
                    }
                    self.emit(json!({"type":"peekMoving","id":id,"ticket":ticket}));
                }
                return;
            }
            Command::PeekMotionComplete { id, ticket } => {
                if let Some(p) = self
                    .peek
                    .as_mut()
                    .filter(|p| p.tab.id == id && p.ticket == ticket && p.moving)
                {
                    if p.phase == PeekPhase::Closing {
                        self.close_peek()
                    } else if p.phase == PeekPhase::Opening {
                        p.phase = PeekPhase::Open;
                        p.moving = false;
                        self.publish_peek();
                        if let Err(e) = self.sync() {
                            self.error(e)
                        }
                    }
                }
                return;
            }
            Command::PeekPromote => {
                self.promote_peek(None);
                return;
            }
            Command::PeekSplit { id } => {
                self.promote_peek(Some(&id));
                return;
            }
            Command::PeekBackdropFailed { id, ticket } => {
                if self
                    .peek
                    .as_ref()
                    .is_some_and(|p| p.tab.id == id && p.ticket == ticket)
                {
                    self.close_peek();
                    self.error("无法解码 Peek 背景，请重试");
                }
                return;
            }
            Command::PeekLayout { id, rect } => {
                // A final resize can arrive after its Peek has closed.
                let Some(p) = self.peek.as_mut().filter(|p| p.tab.id == id && rect.valid()) else { return; };
                p.rect = Some(rect);
                self.capture_opening_surface();
            }
            Command::Navigate { url, id: None } if self.peek.is_some() => {
                match model::normalize_with(&url, &self.state.settings).and_then(|url| {
                    if model::is_web(&url) {
                        Ok(url)
                    } else {
                        Err("Peek 仅支持网页".into())
                    }
                }) {
                    Ok(url) => {
                        let peek = self.peek.as_mut().unwrap();
                        match peek.page.load_url(&url, false) {
                            Ok(()) => {
                                peek.tab.url = url.clone();
                                peek.page.url = url;
                                peek.tab.loading = true;
                                self.publish_peek()
                            }
                            Err(e) => self.error(e),
                        }
                    }
                    Err(e) => self.error(e),
                }
                return;
            }
            Command::Close { id: None } if self.peek.is_some() => {
                self.request_peek_close();
                return;
            }
            Command::Ready => {
                self.state_publisher.receiver_ready();
                self.ready = true;
                self.shell_frame = None;
                self.apply_codex_access();
                if self.web_preference_failures.web_rtc {
                    self.error("无法应用 WebRTC 地址保护设置，请重启 Rove 后重试。");
                }
                if self.web_preference_failures.secure_dns {
                    self.error("安全 DNS 设置未能应用，请重启 Rove 后重试。");
                }
                if self.website_language_failed {
                    self.error("无法应用网站语言，已使用系统语言。");
                }
                if let Some(message) = self.update_message.take() {
                    self.toast(&message, None);
                }
                if let Some(update) = &self.downloaded_update {
                    self.publish_update(update.report.clone());
                }
                self.open_external_urls(event_loop);
                if let Err(e) = self.update_window_frame() {
                    self.error(e);
                }
                self.publish();
                self.publish_downloads(false);
                self.publish_default_browser();
                self.publish_sleep_state();
                self.publish_reader();
                self.publish_read_aloud();
                self.publish_permission_rules();
                if let Err(e) = self.sync() {
                    self.error(e);
                }
                if self.state.onboarding.completed && !self.state.extension_pins.is_empty() {
                    self.extension_command(Command::ListExtensions);
                }
                if self.icon_refresh {
                    self.icon_refresh = false;
                    self.refresh_saved_icons();
                }
                return;
            }
            Command::Presented => {
                if let Some(startup) = &mut self.startup {
                    startup.presented = true;
                }
                return;
            }
            Command::Layout { primary, secondary, sidebar, viewport, live_resize, sidebar_motion } => {
                if self.minimized_mcp_tab() { return; }
                self.receive_sidebar_resize();
                if self.split_handle.as_ref().is_some_and(|handle| handle.dragging())
                    || self.sidebar_handle.as_ref().is_some_and(|handle| handle.dragging()) { return; }
                let Some(window) = &self.window else { return; };
                let size = window.inner_size().to_logical::<f64>(window.scale_factor());
                let current = crate::layout::Viewport { width: size.width, height: size.height };
                // A renderer can finish an older resize after the native window
                // has moved on. It must not shrink the pages back to that frame.
                if viewport.is_some_and(|viewport| !viewport.matches(current)) { return; }
                if self.sidebar_expected_width.zip(sidebar).is_some_and(|(width, rect)| {
                    let actual = if rect.x > primary.x { current.width - rect.x } else { rect.x + rect.width };
                    (actual - width).abs() > 1.
                }) { return; }
                let finish_sidebar = self.sidebar_motion && !sidebar_motion;
                if primary.valid_page() && secondary.is_none_or(|r| r.valid_page()) {
                    self.primary = primary;
                    self.secondary = secondary;
                    self.layout_viewport = Some(current);
                    self.sidebar_rect = sidebar;
                    self.sidebar_expected_width = None;
                    self.live_resize = live_resize;
                    self.sidebar_motion = sidebar_motion;
                } else {
                    return;
                }
                if let Some(exit) = &mut self.split_exit {
                    // Ignore a stale two-pane report sent before state changed.
                    exit.layout_ready = secondary.is_none();
                    self.recover_split_exit();
                    return;
                }
                // Capture the original full-size page BEFORE committing the
                // split slots. Its frozen presentation moves first.
                let pair = self.secondary.filter(|r| r.width > 0. && r.height > 0.)
                    .and_then(|_| self.state.active()?.split_with.as_ref())
                    .map(|other| (self.state.active_tab.clone(), other.clone()));
                if pair != self.presented_split {
                    self.split_entry_pending = pair.is_some() && self.state.settings.animation_enabled("splitEnter");
                    self.presented_split = pair;
                }
                if self.split_entry_pending {
                    self.animate_split_entry();
                    return;
                }
                let result = self.sync_page_bounds().and_then(|changed| {
                    if finish_sidebar {
                        for page in self.pages.values() {
                            if page.resize_surface.dragging() && !page.resize_surface.relocating() {
                                page.split_pane().end_preview(true)?;
                            }
                        }
                        // Reapply final corners after releasing the frozen plane.
                        self.sync_page_bounds()?;
                    }
                    // Showing a newly created controller can change its z-order.
                    if changed { self.sync_layout() } else { Ok(()) }
                });
                if let Err(e) = result {
                    self.error(e);
                }
                return;
            }
            Command::Overlay { visible, command, .. } => {
                if visible {
                    self.close_page_menu();
                    self.close_extension_menu();
                    self.finish_split_resize();
                    self.dismiss_tab_preview();
                }
                if visible && !self.overlay && !command { self.refresh_visible_thumbnails(); }
                self.overlay = visible;
                if !visible { self.tab_drag_cutouts = [None; 2]; }
                if !visible && self.split_entry_pending {
                    self.animate_split_entry();
                } else if let Err(e) = self.sync_layout() { self.error(e); }
                // PopupLayer requests focus once its input region is installed.
                // Tab dragging also uses Overlay and keeps shell capture.
                if !visible {
                    if let Some(page) = self.page() {
                        let _ = page.focus();
                    }
                }
                return;
            }
            Command::TabDropTarget { rect, preview } => {
                let cutouts = [rect, preview];
                if cutouts.into_iter().flatten().any(|r| {
                    // The row can partly leave the client area while the pointer is captured.
                    let bounds = Rect { x: r.x.abs(), y: r.y.abs(), ..r };
                    !self.overlay || !bounds.valid() || r.width <= 0. || r.height <= 0.
                }) { return; }
                if cutouts.iter().all(Option::is_none) && self.tab_drag_cutouts.iter().all(Option::is_none) { return; }
                self.tab_drag_cutouts = cutouts;
                if let Err(e) = self.sync_page_bounds() { self.error(e); }
                return;
            }
            Command::PopupReady => {
                self.popup_ready = true;
                self.close_page_menu();
                self.publish_reader();
                self.publish_read_aloud();
                self.publish_codex();
                self.state_publisher.receiver_ready();
                self.publish();
                self.emit(json!({"type":"popupState","popup":self.popup_state}));
                self.emit(json!({"type":"quitConfirmation","visible":self.quit_pending}));
                if self.ready && self.state.onboarding.completed && !self.state.extension_pins.is_empty() {
                    self.extension_command(Command::ListExtensions);
                } else {
                    self.publish_extensions(None);
                }
                self.publish_downloads(false);
                self.publish_peek();
                self.publish_sleep_state();
                self.sync_permissions();
                self.emit(self.permission_state.clone());
                self.publish_permission_rules();
                return;
            }
            Command::PageContextMenuResult { ticket, command } => {
                self.complete_page_menu(ticket, command);
                return;
            }
            Command::CaptureContextMenuBackdrop { ticket } => {
                self.capture_context_menu_backdrop(ticket);
                return;
            }
            Command::PermissionAnswer { id, allowed, remember } => {
                self.answer_permission(&id, allowed, remember);
                return;
            }
            Command::PermissionRule { scope, allowed } => {
                self.update_permission_rule(scope, allowed);
                return;
            }
            Command::PopupState { popup } => {
                if let Some(patch) = popup.as_object() {
                    let was_open = self.space_form_open();
                    let was_creating = self.space_creation_open();
                    if patch.get("extensionMenuAnchor").is_some() {
                        self.extension_view.take();
                    }
                    for (key, value) in patch { self.popup_state.insert(key.clone(), value.clone()); }
                    self.emit(json!({"type":"popupState","popup":patch}));
                    let form_open = self.space_form_open();
                    if form_open != was_open || was_creating != self.space_creation_open() {
                        self.finish_split_resize();
                        if let Err(e) = self.sync_layout() { self.error(e); }
                        if form_open {
                            if let Some(ui) = &self.ui { let _ = ui.focus(); }
                        }
                    } else if patch.contains_key("spaceThemeRect") || patch.contains_key("spaceIconRect") {
                        if let Err(e) = self.sync_page_bounds() { self.error(e); }
                    }
                }
                return;
            }
            Command::OpenExtensionView { id, rect } => {
                if !self.popup_state.get("extensionMenuAnchor").is_some_and(|anchor| anchor.is_object()) {
                    return;
                }
                if !self.can_show_extension_view(rect) {
                    self.emit(json!({"type":"extensionView","phase":"error"}));
                } else if let Err(error) = self.open_extension_view(&id, rect) {
                    self.emit(json!({"type":"extensionView","phase":"error","message":error.to_string()}));
                }
                return;
            }
            Command::ExtensionViewBounds { rect } => {
                self.resize_extension_view(rect);
                return;
            }
            Command::CloseExtensionView => {
                self.extension_view.take();
                if let Some(popup) = &self.popup { let _ = popup.focus(); }
                return;
            }
            Command::PopupLayer { regions, cutout, above_peek, focus, downloads, tooltip_only } => {
                if regions.len() + above_peek.len() > 16 || !regions.iter().chain(&above_peek).all(|r| r.valid()) || cutout.is_some_and(|r| !r.valid()) { return; }
                self.download_popup_visible = downloads;
                if let (Some(popup), Some(window)) = (&self.popup, &self.window) {
                    let result = WindowClip::popup(popup.hwnd(), &regions, cutout, &above_peek, window.scale_factor());
                    if result.is_ok() {
                        if !tooltip_only { self.popup_has_regions = !regions.is_empty() || !above_peek.is_empty(); }
                        if focus && (self.fullscreen_page.is_none() || self.page_menu.is_some()) { let _ = popup.focus(); }
                    }
                    if let Err(e) = result { self.error(e); }
                }
                // A hover changes the clip without opening or closing an interactive surface.
                if tooltip_only { return; }
                let page_menu_focus = self.page_menu_focus.take();
                if regions.is_empty() {
                    if self.space_form_open() {
                        if let Some(ui) = &self.ui { let _ = ui.focus(); }
                    }
                    else if let Some(view) = page_menu_focus.and_then(|source| self.page_menu_source(source)) { let _ = view.focus(); }
                    else if let Some(page) = self.page() { let _ = page.focus(); }
                    else if let Some(ui) = &self.ui { let _ = ui.focus(); }
                }
                if !downloads {
                    if let Some(id) = self.pending_download_review.take() {
                        self.review_download(id);
                    }
                }
                return;
            }
            Command::Restart => {
                let Some(event_loop) = event_loop else { return };
                if event_loop.exiting() || self.updating || !self.flush_session() { return; }
                match crate::instance::restart() {
                    Ok(()) => event_loop.exit(),
                    Err(error) => self.error(format!("无法重新启动 Rove：{error}")),
                }
                return;
            }
            Command::QuitResponse { confirm, always } => {
                if !self.quit_pending { return; }
                self.quit_pending = false;
                if confirm {
                    if always { self.state.settings.ask_before_quit = false; }
                    self.save();
                    if let Some(e) = event_loop { e.exit(); }
                } else {
                    self.emit(json!({"type":"quitConfirmation","visible":false}));
                    self.recover_webviews();
                }
                return;
            }
            Command::Window { action } => {
                if let Some(w) = &self.window {
                    match action.as_str() {
                        "inPrivate" => {
                            if let Err(error) = crate::inprivate::launch(self.state.settings.horizontal_tabs) { self.error(error.to_string()); }
                        }
                        "close" => {
                            if !self.confirm_quit() { return; }
                            self.save();
                            if let Some(e) = event_loop {
                                e.exit()
                            }
                        }
                        "minimize" => w.set_minimized(true),
                        "maximize" => w.set_maximized(!w.is_maximized()),
                        _ => {}
                    }
                }
                return;
            }
            Command::SplitRatio { id, other, ratio } => {
                if self.state.set_split_ratio(&id, &other, ratio) {
                    self.save();
                    self.publish();
                }
                return;
            }
            Command::SwapSplit { id, other } => {
                if let Err(error) = self.swap_split(&id, &other) { self.error(error); }
                return;
            }
            Command::Suggest { query, ticket } => {
                if !self.state.settings.search_suggestions || self.state.settings.search_engine != "google" { self.emit(json!({"type":"suggestions","ticket":ticket,"suggestions":[]})); return; }
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let _ = proxy.send_event(Event::Suggestions(ticket, crate::suggestions::fetch(&query)));
                });
                return;
            }
            Command::History { query, ticket } => {
                self.history_search.submit(query.chars().take(500).collect(), ticket);
                return;
            }
            Command::HistoryPage { ticket, mut query } => {
                let proxy = self.proxy.clone();
                query.query = query.query.chars().take(500).collect();
                if let Some(urls) = &mut query.urls {
                    urls.truncate(30);
                }
                self.session_writer.history_page(query, move |result| {
                    let _ = proxy.send_event(Event::HistoryPage(ticket, result));
                });
                return;
            }
            Command::HistoryEdit { ticket, change } => {
                let proxy = self.proxy.clone();
                self.session_writer.edit_history(change, move |result| {
                    let _ = proxy.send_event(Event::HistoryEdited(ticket, result));
                });
                return;
            }
            Command::Reader { id } => { self.toggle_reader(id.as_deref()); return; }
            Command::ReaderClose => {
                self.dismiss_reader(); return;
            }
            Command::ReaderPreferences { preferences } => { self.apply_reader_preferences(preferences); return; }
            Command::ReadAloud { id } => { self.toggle_read_aloud(id); return; }
            Command::ReadAloudStop => { self.stop_read_aloud(); return; }
            Command::FindOpen => {
                self.open_find();
                return;
            }
            Command::PrintPage => {
                if let Some(page) = self.page_output_target(true).filter(|_| self.page_save.is_none()) {
                    if let Err(error) = crate::page_output::print(&page.view) {
                        self.toast(&error, None);
                    }
                }
                return;
            }
            Command::SavePageAs => {
                if let Some(page) = self.page_output_target(false).filter(|_| self.page_save.is_none()) {
                    let proxy = self.proxy.clone();
                    let choose_proxy = proxy.clone();
                    match crate::page_output::SaveRequest::start(
                        &page.view,
                        page.save_path.clone(),
                        move || choose_proxy.send_event(Event::ChoosePageSavePath).is_ok(),
                        move |result| { let _ = proxy.send_event(Event::PageSaveFinished(result)); },
                    ) {
                        Ok(save) => self.page_save = Some(save),
                        Err(error) => self.toast(&error, None),
                    }
                }
                return;
            }
            Command::PageScreenshot { copy } => {
                self.start_screenshot(None, copy);
                return;
            }
            Command::ScreenshotPreviewAction { ticket, action } => {
                self.screenshot_card_action(&ticket, &action);
                return;
            }
            Command::FindClose => {
                self.close_find(true);
                self.focus_page_or_ui();
                return;
            }
            Command::FindStart { query, both } => {
                self.start_find(&query, both);
                return;
            }
            Command::FindNext { backwards, pane } => {
                let result = self.find.iter().find(|(side, _)| *side == pane)
                    .map(|(_, session)| session.next(backwards));
                if let Some(Err(e)) = result {
                    self.error(e);
                }
                return;
            }
            Command::Zoom { action } => {
                if self.peek.is_none() && self.reader.as_ref().is_some_and(|r| r.id == self.state.active_tab) {
                    let mut preferences = self.state.reader_preferences.clone();
                    preferences.step(&action);
                    let percent = preferences.size as u32 * 5;
                    self.apply_reader_preferences(preferences);
                    self.toast(&format!("文字 {percent}%"), None);
                    return;
                }
                let (tab, page, in_peek) = if let Some(peek) = self.peek.as_mut() {
                    (&mut peek.tab, &peek.page, true)
                } else {
                    let id = &self.state.active_tab;
                    let Some(page) = self.pages.get(id) else { return };
                    let Some(tab) = self.state.tabs.iter_mut().find(|tab| &tab.id == id) else { return };
                    (tab, page, false)
                };
                if !model::is_web(&tab.url) {
                    return;
                }
                let default = self.state.settings.default_page_zoom;
                let current = crate::site::zoom_factor(&page.view).unwrap_or(default);
                let factor = match action.as_str() {
                    "reset" => default,
                    "out" => model::next_zoom(current, -1),
                    _ => model::next_zoom(current, 1),
                };
                if page.set_zoom(factor).is_err() {
                    return;
                }
                let site = model::site_key(&tab.url);
                // Tab zoom is local. A reset can inherit the default unless the site has its own scale.
                if tab.zoom.is_some() {
                    let site_uses_default = site.as_ref().and_then(|site| self.state.site_zoom.get(site))
                        .is_none_or(|zoom| (*zoom - default).abs() <= 0.001);
                    tab.zoom = (action != "reset" || !site_uses_default).then_some(factor);
                    if !in_peek {
                        self.save();
                        self.publish();
                    }
                } else if let Some(site) = site {
                    if (factor - default).abs() <= 0.001 {
                        self.state.site_zoom.remove(&site);
                    } else {
                        self.state.site_zoom.insert(site, factor);
                    }
                    self.save();
                }
                self.emit(json!({"type":"zoom","factor":factor}));
                self.emit(json!({"type":"zoomNotice","factor":factor}));
                return;
            }
            Command::Mute { id, muted } => {
                let target = id.or_else(|| Some(self.state.active_tab.clone()));
                let mut changed = None;
                if let Some(target) = target {
                    if let Some(tab) = self.state.tabs.iter_mut().find(|tab| {
                        tab.id == target || tab.bookmark_id.as_deref() == Some(target.as_str())
                    }) {
                        let next = muted.unwrap_or(!tab.muted);
                        if tab.muted != next {
                            tab.muted = next;
                            changed = Some((tab.id.clone(), next));
                        }
                    }
                }
                if let Some((tab_id, next)) = changed {
                    if let Some(page) = self.pages.get(&tab_id) {
                        let _ = crate::site::set_muted(&page.view, next);
                    }
                    self.save();
                    self.publish();
                }
                return;
            }
            Command::MediaControl { id, url, action, ticket } => {
                if let Some(page) = self.pages.get(&id).filter(|page| {
                    page.navigation.current.borrow().split('#').next() == Some(url.as_str())
                }) {
                    let was_sleeping = page.wake();
                    let target = id.clone();
                    let proxy = self.proxy.clone();
                    page.media.control(&page.view, action, &url, move |outcome| {
                        let _ = proxy.send_event(Event::MediaControlFinished(target.clone(), ticket, outcome));
                    });
                    if was_sleeping {
                        self.emit(json!({"type":"sleep","id":id,"asleep":false}));
                    }
                } else {
                    self.emit(json!({"type":"mediaResult","id":id,"ticket":ticket,"mediaOutcome":"cancelled"}));
                }
                return;
            }
            Command::NowPlayingDetails { id, url, ticket } => {
                if let Some(page) = self.pages.get(&id).filter(|page| {
                    page.navigation.current.borrow().split('#').next() == Some(url.as_str())
                }) {
                    let proxy = self.proxy.clone();
                    page.media.details(&page.view, move |details| {
                        let _ = proxy.send_event(Event::NowPlayingDetails(id.clone(), ticket, details));
                    });
                } else {
                    self.emit(json!({"type":"nowPlayingDetails","id":id,"ticket":ticket}));
                }
                return;
            }
            Command::ClearStep => {
                // Zigzag's sidebar Clear: old tabs first, then the others, then
                // the tab being looked at and its split partner.
                let plan = self.state.clear_targets(&self.playing, model::now_secs());
                self.close_batch(plan.ids, plan.faded);
                return;
            }
            Command::CloseOthers { id } => {
                let base = id.or_else(|| Some(self.state.active_tab.clone()));
                let targets = self.state.tabs_to_dismiss(false, base.as_deref());
                self.close_batch(targets, false);
                return;
            }
            Command::CloseBelow { id } => {
                let base = id.or_else(|| Some(self.state.active_tab.clone()));
                let targets = self.state.tabs_to_dismiss(true, base.as_deref());
                self.close_batch(targets, false);
                return;
            }
            Command::UndoBatch => {
                self.undo_batch();
                return;
            }
            Command::DownloadAction { id, action } => {
                self.download_action(id, &action);
                return;
            }
            Command::DownloadThumbnails => {
                if self.loading_download_thumbnails { return; }
                let files = self.downloads.borrow().file_checks();
                if files.is_empty() { return; }
                let proxy = self.proxy.clone();
                self.loading_download_thumbnails = std::thread::Builder::new()
                    .name("rove-library-images".into()).spawn(move || {
                        let images = files.into_iter().filter_map(|(id, path)| {
                            crate::capture::download_thumbnail(&path).map(|image| (id, image))
                        }).collect();
                        let _ = proxy.send_event(Event::DownloadThumbnails(images));
                    }).is_ok();
                return;
            }
            Command::DownloadsPanel { open } => {
                // The UI owns visibility; refresh files when the user looks at
                // the list, rather than on every download's progress event.
                self.downloads_open.set(open);
                if open {
                    self.publish_downloads(true);
                }
                return;
            }
            Command::CopyText { text, request_id } => {
                let result = match self.window_hwnd() {
                    Some(owner) if !text.is_empty() && text.len() <= 8192 =>
                        crate::clipboard::write_text(owner, &text).map_err(|e| format!("复制失败：{e}")),
                    _ => Err("无法复制这个链接".to_owned()),
                };
                if let Some(request_id) = request_id {
                    self.emit(json!({"type":"copyResult","requestId":request_id,"ok":result.is_ok()}));
                }
                if let Err(message) = result {
                    self.error(message);
                }
                return;
            }
            Command::Back { ref id } | Command::Forward { ref id } | Command::Reload { ref id } => {
                if let Some(page) = self.history_page(id.as_deref()) {
                    let action = match c {
                        Command::Back { .. } => HistoryAction::Back,
                        Command::Forward { .. } => HistoryAction::Forward,
                        _ => HistoryAction::Reload,
                    };
                    if let Err(error) = action.navigate(page) {
                        self.error(error);
                    }
                } else if matches!(c, Command::Reload { .. }) {
                    // A failed or rate-limited recovery can leave a visible tab
                    // without a controller. Explicit reload must still work.
                    let target = id.as_ref().unwrap_or(&self.state.active_tab);
                    if self.state.visible_tab(target) && self.state.tabs.iter()
                        .any(|tab| &tab.id == target && model::is_tab_page(&tab.url))
                    {
                        if let Err(error) = self.sync() { self.error(error); }
                    }
                }
                return;
            }
            Command::Sidebar | Command::SidebarFocus => {
                // Reversing a shortcut keeps the current compositor plane alive.
                // Ordinary sync() cancels resize surfaces, so only publish state.
                if let Some(handle) = &self.sidebar_handle { handle.cancel(); }
                if let Some(handle) = &self.split_handle { handle.cancel(); }
                self.receive_sidebar_resize();
                self.receive_split_resize();
                self.dismiss_tab_preview();
                if let Err(error) = self.state.apply(&c) { self.error(error); return; }
                self.save();
                self.publish();
                return;
            }
            Command::SiteKeepAwake { enabled, .. } => {
                if let Err(error) = self.state.apply(&c) { self.error(error); return; }
                if enabled { self.wake_exempt_sleeping(); }
                self.save();
                self.publish();
                return;
            }
            _ => {
                if self.split_exit.is_some() { self.finish_split_resize(); }
                self.dismiss_tab_preview();
                if matches!(
                    c,
                    Command::Activate { .. }
                        | Command::OpenBookmark { .. }
                        | Command::SwitchSpace { .. }
                        | Command::New { .. }
                        | Command::OpenAfter { .. }
                        | Command::OpenExtensionTab { .. }
                        | Command::OpenHistory
                ) {
                    self.refresh_visible_thumbnails();
                }
                if matches!(
                    c,
                    Command::New { .. }
                        | Command::OpenAfter { .. }
                        | Command::OpenExtensionTab { .. }
                        | Command::Activate { .. }
                        | Command::OpenBookmark { .. }
                        | Command::Close { .. }
                        | Command::CloseOthers { .. }
                        | Command::CloseBelow { .. }
                        | Command::SwitchSpace { .. }
                        | Command::CreateSpace { .. }
                        | Command::Restore { .. }
                        | Command::Move { .. }
                        | Command::PlaceTab { .. }
                ) {
                    self.close_peek();
                }
                if let Err(error) = self.begin_split_exit(&c) {
                    self.finish_split_resize();
                    self.error(error);
                }
                let previous_default_zoom = self.state.settings.default_page_zoom;
                let previous_read_aloud = self.state.settings.read_aloud_enabled;
                let previous_tracking = self.state.settings.tracking_protection;
                if let Err(e) = self.state.apply(&c) {
                    self.finish_split_resize();
                    self.error(e);
                    return;
                }
                if self.state.settings.tracking_protection != previous_tracking
                    && self.update_tracking_protection().is_err()
                {
                    self.state.settings.tracking_protection = previous_tracking;
                    self.error("无法应用跟踪防护等级，请重试。");
                }
                // A tab closed through the generic path stops being "playing".
                self.playing.retain(|id| self.state.tabs.iter().any(|tab| &tab.id == id));
                if matches!(c, Command::UpdateSettings { .. }) {
                    if self.live_settings.borrow().reduce_motion != self.state.settings.reduce_motion {
                        for page in self.pages.values().chain(self.peek.iter().map(|p| &p.page))
                            .chain(self.reader.iter().map(|reader| &reader.original)) {
                            page.sync_page_motion(self.state.settings.reduce_motion);
                        }
                    }
                    *self.live_settings.borrow_mut() = self.state.settings.clone();
                    if let Some(page) = self.reader.as_ref().and_then(|reader| self.pages.get(&reader.id)) {
                        let _ = page.view.evaluate_script(&crate::reader::animation_settings(&self.state.settings));
                    }
                    if !self.state.settings.workspace_number_hints {
                        self.workspace_hint_tracking = false;
                        self.set_workspace_hints(false);
                    }
                    if self.state.settings.default_page_zoom != previous_default_zoom {
                        self.apply_default_page_zoom();
                    }
                    if self.state.settings.read_aloud_enabled != previous_read_aloud {
                        self.announce_read_aloud_setting();
                    }
                    if self.update_offer.as_ref().is_some_and(|offer| {
                        offer.channel.as_str() != self.state.settings.update_channel
                            || offer.source != self.state.settings.update_source()
                    }) {
                        self.update_offer = None;
                        self.downloaded_update = None;
                    }
                    let mut errors = vec![];
                    let language = &self.state.settings.language;
                    for page in self.pages.values().chain(self.peek.iter().map(|p| &p.page)) {
                        page.error_page.set_language(&page.view, language);
                    }
                    for render in self.preview_renders.values() {
                        render.error_page.set_language(&render.view, language);
                    }
                    for view in self.pages.values().map(|p| &p.view).chain(self.peek.iter().map(|p| &p.page.view)).chain(self.preview_renders.values().map(|p| &p.view)) {
                        if let Err(e) = crate::web_settings::apply(view, &self.state.settings) { errors.push(e); }
                        if !self.state.settings.autofill { let _ = view.evaluate_script("window.dispatchEvent(new Event('__rove_disable_imported_logins'))"); }
                    }
                    for error in errors { self.error(error); }
                    // Zigzag's sleep setting is a switch: off gives every
                    // suspended page back at once.
                    if !self.state.settings.sleep_tabs {
                        self.wake_all_sleeping();
                    }
                }
                self.save();
                self.publish();
            }
        }
        let sync = match warm_switch {
            Some(from) => self.sync_warm_switch(&from).or_else(|_| self.sync()),
            None => self.sync(),
        };
        if let Err(e) = sync {
            self.error(e)
        }
        if reopen_history {
            self.emit(json!({"type":"historyRefresh"}));
        }
        if focus_after_transition && !self.overlay {
            if let Some(p) = self.page() {
                let _ = p.focus();
            } else if let Some(ui) = &self.ui {
                let _ = ui.focus();
            }
        }
        if zoom_after_transition {
            self.emit_active_zoom();
        }
    }
}
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let window = event_loop.create_window(
                Window::default_attributes()
                    .with_title(if crate::inprivate::enabled() { "Rove — InPrivate" } else { "Rove" })
                    .with_window_icon(Some(app_icon()?))
                    .with_decorations(false)
                    .with_transparent(true)
                    // Let WebView2 alpha reach the desktop/system backdrop.
                    .with_no_redirection_bitmap(true)
                    .with_visible(false)
                    .with_resizable(true)
                    .with_inner_size(LogicalSize::new(self.window_size.width, self.window_size.height))
                    .with_min_inner_size(LogicalSize::new(480, 400)),
            )?;
            let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
                return Err("无法获取窗口句柄".into());
            };
            let root = HWND(handle.hwnd.get() as *mut _);
            crate::caption::center_on_startup(root);
            let proxy = self.proxy.clone();
            let pending_layout = self.pending_layout.clone();
            let dark = self.state.theme == "dark";
            self.state_publisher = crate::state_snapshot::Publisher::initialized(&self.state);
            let initialization = format!(
                // Document-created scripts may run before documentElement exists.
                // App.onMounted sets the DOM attribute before the hidden window is shown.
                "window.__ERA_NATIVE__=true;window.__ERA_INPRIVATE__={};window.__ERA_DRAG_CHANNEL__='{}';window.__ERA_INITIAL_STATE__={};window.__ERA_WEB_RTC_PREFERENCE_FAILED__={};window.__ERA_SECURE_DNS_PREFERENCE_FAILED__={};window.__ERA_DEVTOOLS_MCP_FROM_ENV__={};window.__ERA_UPDATE_RESTART__={};",
                crate::inprivate::enabled(),
                uuid::Uuid::new_v4(),
                serde_json::to_string(&self.state)?,
                self.web_preference_failures.web_rtc,
                self.web_preference_failures.secure_dns,
                self.devtools_mcp_from_env,
                self.update_message.is_some(),
            );
            let mut ui_context = WebContext::new(Some(self.ui_data.clone()));
            let ui=WebViewBuilder::new_with_web_context(&mut ui_context)
                .with_incognito(crate::inprivate::enabled())
                .with_custom_protocol("era".into(),|_,req|{
                    let path=req.uri().path().trim_start_matches('/');
                    let file=ASSETS.get_file(if path.is_empty(){"index.html"}else{path});
                    let mime=if path.ends_with(".js"){"text/javascript"}else if path.ends_with(".css"){"text/css"}else if path.ends_with(".woff2"){"font/woff2"}else{"text/html"};
                    wry::http::Response::builder().status(if file.is_some(){200}else{404})
                        .header("Content-Type",mime)
                        .header("Content-Security-Policy","default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https: data:; connect-src https://github-contributions-api.jogruber.de; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'")
                        .body(Cow::Borrowed(file.map(|f|f.contents()).unwrap_or(b"Not found"))).unwrap()
                }).with_https_scheme(true).with_url("era://ui/index.html")
                .with_additional_browser_args(self.ui_args.clone())
                .with_background_color(surface_color(dark))
                .with_transparent(true)
                .with_theme(if dark { wry::Theme::Dark } else { wry::Theme::Light })
                .with_hotkeys_zoom(false)
                .with_initialization_script(&initialization)
                .with_navigation_handler(|url|url=="https://era.ui/index.html"||url=="era://ui/index.html")
                .with_ipc_handler(move|req|{
                    if req.uri().scheme_str()!=Some("https")||req.uri().host()!=Some("era.ui")||req.uri().path()!="/index.html"||req.body().len()>16384{return}
                    if let Ok(c)=serde_json::from_str::<Command>(req.body()){
                        if let Command::Layout { primary, secondary, sidebar, viewport, live_resize, sidebar_motion } = c {
                            if primary.valid_page() && secondary.is_none_or(|r| r.valid_page())
                                && sidebar.is_none_or(|r| r.valid())
                                && viewport.is_none_or(|v| v.valid())
                                && pending_layout.replace(Some(PageLayout { primary, secondary, sidebar, viewport, live_resize, sidebar_motion })).is_none() {
                                let _ = proxy.send_event(Event::Layout);
                            }
                        } else { let _=proxy.send_event(Event::Command(c)); }
                    }
                }).build_as_child(&window)?;
            crate::inprivate::verify(&ui)?;
            self.track_webview_focus(&ui)?;
            if let Err(error) = crate::inprivate::register_task() {
                eprintln!("Rove taskbar: {error}");
            }
            if let Some(data) = self.context.data_directory().filter(|_| !self.state.settings.website_language.is_empty()) {
                match web_settings::browsing_environment(
                    data, self.web_args.clone(),
                    self.font_fingerprint_protection, &self.state.settings.website_language,
                ) {
                    Ok(environment) => self.web_environment = Some(environment),
                    Err(error) => {
                        self.website_language_failed = true;
                        eprintln!("Rove website language: {error}");
                    }
                }
            }
            // Both trusted UI surfaces share a data directory and options.
            let ui_environment = ui.environment();
            let proxy = self.proxy.clone();
            let popup=WebViewBuilder::new_with_web_context(&mut ui_context)
                .with_incognito(crate::inprivate::enabled())
                .with_custom_protocol("era".into(),|_,req|{
                    let path=req.uri().path().trim_start_matches('/');
                    let file=ASSETS.get_file(if path.is_empty(){"index.html"}else{path});
                    let mime=if path.ends_with(".js"){"text/javascript"}else if path.ends_with(".css"){"text/css"}else if path.ends_with(".woff2"){"font/woff2"}else{"text/html"};
                    wry::http::Response::builder().status(if file.is_some(){200}else{404})
                        .header("Content-Type",mime)
                        .header("Content-Security-Policy","default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https: data:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'")
                        .body(Cow::Borrowed(file.map(|f|f.contents()).unwrap_or(b"Not found"))).unwrap()
                }).with_https_scheme(true).with_url("era://ui/index.html?popup")
                .with_additional_browser_args(self.ui_args.clone())
                .with_environment(ui_environment)
                .with_background_color((0, 0, 0, 0))
                .with_transparent(true)
                .with_theme(if dark { wry::Theme::Dark } else { wry::Theme::Light })
                .with_hotkeys_zoom(false)
                .with_initialization_script(format!("{initialization}window.__ERA_POPUP__=true;"))
                .with_navigation_handler(|url|url=="https://era.ui/index.html?popup"||url=="era://ui/index.html?popup")
                .with_ipc_handler(move|req|{
                    if req.uri().scheme_str()!=Some("https")||req.uri().host()!=Some("era.ui")||req.uri().path()!="/index.html"||req.body().len()>16384{return}
                    if let Ok(c)=serde_json::from_str::<Command>(req.body()){let _=proxy.send_event(Event::Command(c));}
                }).build_as_child(&window)?;
            crate::inprivate::verify(&popup)?;
            self.track_webview_focus(&popup)?;
            popup.set_bounds(wry::Rect { position: LogicalPosition::new(0, 0).into(), size: window.inner_size().into() })?;
            WindowClip::popup(popup.hwnd(), &[], None, &[], window.scale_factor())?;
            self.popup = Some(popup);
            ui.set_bounds(wry::Rect {
                position: LogicalPosition::new(0, 0).into(),
                size: window.inner_size().into(),
            })?;
            let caption = crate::caption::Caption::new(root, ui.hwnd())?;
            caption.refresh(window.scale_factor())?;
            self.caption = Some(caption);
            let contact_proxy = self.proxy.clone();
            crate::touchpad::listen(root, move |down| {
                let _ = contact_proxy.send_event(Event::TouchpadContact(down));
            });
            let proxy = self.proxy.clone();
            let pending_layout = self.pending_layout.clone();
            let split_ui = ui.webview();
            self.split_handle = Some(crate::split::SplitHandle::new(
                root,
                self.popup.as_ref().unwrap().hwnd(),
                move || {
                    pending_layout.take();
                    let _ = proxy.send_event(Event::SplitResize);
                },
                move |guide| {
                    let event = match guide {
                        crate::split::Guide::Hover(visible) => json!({ "type": "splitHover", "visible": visible }),
                        crate::split::Guide::Click => json!({ "type": "splitClick" }),
                    };
                    let _ = unsafe { split_ui.PostWebMessageAsJson(&HSTRING::from(event.to_string())) };
                },
            )?);
            self.ui = Some(ui);
            let proxy = self.proxy.clone();
            let pending_layout = self.pending_layout.clone();
            let sidebar_ui = self.ui.as_ref().unwrap().webview();
            self.sidebar_handle = Some(crate::sidebar::SidebarHandle::new(
                root, self.popup.as_ref().unwrap().hwnd(),
                move || { pending_layout.take(); let _ = proxy.send_event(Event::SidebarResize); },
                move |width, resizing, reset, left_width| {
                    let event = json!({ "type": "sidebarResize", "width": width, "resizing": resizing,
                        "reset": reset, "leftWidth": left_width });
                    // Native input -> shell message, without a timer, winit
                    // event hop, ExecuteScript request or returned result.
                    let _ = unsafe { sidebar_ui.PostWebMessageAsJson(&HSTRING::from(event.to_string())) };
                },
            )?);
            self.window = Some(window);
            self.startup = Some(startup::FirstShow::new(Instant::now()));
            self.update_window_frame()?;
            Ok(())
        })();
        if let Err(e) = result {
            self.error(e);
            event_loop.exit()
        }
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        self.recover_webviews();
        match event {
            Event::TouchpadContact(down) => {
                if let Some(ui) = &self.ui {
                    let message = json!({ "type": "touchpadContact", "down": down });
                    let _ = unsafe { ui.webview().PostWebMessageAsJson(&HSTRING::from(message.to_string())) };
                }
            }
            Event::Agent(request) => {
                use agent_bridge::{Command as AgentCommand, Response};
                let response = if Instant::now() >= request.deadline {
                    Response::error("timeout")
                } else if let Some(window) = self.window.as_ref().filter(|_| {
                    self.ready && self.state.onboarding.completed && !self.quit_pending && !self.updating
                }) {
                    match request.command {
                        AgentCommand::Background(command) => self
                            .agent_tabs
                            .get_or_insert_with(|| crate::agent_tabs::Tabs::new(
                                self.agent_data.clone(),
                                self.font_fingerprint_protection,
                            ))
                            .run(window, command),
                        AgentCommand::Browser(command) => self
                            .agent_browser(command, event_loop)
                            .map_or_else(Response::error, Response::ok),
                        AgentCommand::Page(command) => {
                            match self.agent_page_target(command.tab_id()) {
                                Ok((page, url)) => crate::agent_page::run(
                                    &page.view, &page.agent_frames, &url, command, request.deadline, request.reply, None,
                                ),
                                Err(code) => { let _ = request.reply.try_send(Response::error(code)); }
                            }
                            return;
                        }
                        AgentCommand::Codex(_) => Response::error("invalid_request"),
                    }
                } else {
                    Response::error("unavailable")
                };
                let _ = request.reply.send(response);
            }
            Event::Codex(request) => {
                use agent_bridge::{Command as AgentCommand, Response};
                let result = if Instant::now() >= request.deadline {
                    Err("timeout")
                } else if !self.ready || !self.state.onboarding.completed || self.quit_pending || self.updating {
                    Err("unavailable")
                } else {
                    use agent_bridge::CodexCommand;
                    match request.command {
                        AgentCommand::Codex(CodexCommand::Status { activity }) => {
                            self.emit(json!({"type":"mcpChecked","agent":activity.agent}));
                            Ok(json!({"connected":true,"browserVersion":env!("CARGO_PKG_VERSION")}))
                        }
                        AgentCommand::Codex(CodexCommand::OpenTab { url, activity }) => {
                            self.codex_open_tab(url, activity, event_loop)
                        }
                        AgentCommand::Codex(CodexCommand::SharedTab { activity }) => {
                            let id = self.state.active_tab.clone();
                            let title = self.state.active().map(|tab| tab.title.chars().take(512).collect::<String>());
                            self.codex_target(&id, activity).map(|(page, url, access)| {
                                crate::agent_page::show_activity(&page.view, access);
                                json!({"id":id,"url":url,"title":title})
                            })
                        }
                        AgentCommand::Codex(CodexCommand::Screenshot { id, activity }) => {
                            let proxy = self.proxy.clone();
                            match self.codex_target(&id, activity) {
                                Ok((page, url, access)) => {
                                    let scope = access.scope;
                                    let generation = page.navigation.external_document.generation();
                                    let reply = request.reply;
                                    let deadline = request.deadline;
                                    crate::agent_page::screenshot(&page.view, access, deadline, move |image| {
                                        let _ = proxy.send_event(Event::CodexScreenshot {
                                            id, url, scope, generation, deadline, reply, image,
                                        });
                                    });
                                    return;
                                }
                                Err(code) => Err(code),
                            }
                        }
                        AgentCommand::Codex(CodexCommand::Page { activity, command }) => match self.codex_target(command.tab_id(), activity) {
                            Ok((page, url, access)) => {
                                crate::agent_page::run(&page.view, &page.agent_frames, &url, command,
                                    request.deadline, request.reply, Some(access));
                                return;
                            }
                            Err(code) => Err(code),
                        },
                        _ => Err("invalid_request"),
                    }
                };
                let _ = request.reply.try_send(result.map_or_else(Response::error, Response::ok));
            }
            Event::CodexScreenshot { id, url, scope, generation, deadline, reply, image } => {
                use agent_bridge::Response;
                // Never let a replacement grant or a reload at the same URL inherit the capture.
                self.reconcile_codex_share();
                let response = if Instant::now() >= deadline {
                    Response::error("timeout")
                } else if !self.ready || !self.codex_grant.as_ref().is_some_and(|grant| {
                    grant.scope == scope && grant.allows(&id, &url)
                }) {
                    Response::error("tab_not_shared")
                } else if !self.agent_page_target(&id).is_ok_and(|(page, current)| {
                    current == url && page.navigation.external_document.generation() == generation
                }) {
                    Response::error("page_changed")
                } else if let Some(data) = image {
                    Response::ok(json!({"data":data}))
                } else {
                    Response::error("screenshot_failed")
                };
                let _ = reply.try_send(response);
            }
            Event::RestoreKeyboardFocus => self.restore_keyboard_focus(),
            Event::WorkspaceHintInput => {
                if self.state.settings.workspace_number_hints {
                    self.workspace_hint_tracking = true;
                }
            }
            Event::PageMenuRequested => self.show_page_menu(),
            Event::ContextMenuBackdrop(ticket, layer, rect, image) => {
                if let Some(popup) = &self.popup {
                    let value = json!({"type":"contextMenuBackdrop", "ticket":ticket, "layer":layer,
                        "rect":{"x":rect.x,"y":rect.y,"width":rect.width,"height":rect.height,"corners":rect.corners}, "image":image});
                    let _ = unsafe { popup.webview().PostWebMessageAsJson(&HSTRING::from(value.to_string())) };
                }
            }
            Event::ExtensionPreparationStarted(request, steps, preview) => {
                if self.extension_preparation == Some(request) {
                    self.extension_preview = preview;
                    self.start_extension_progress(steps);
                }
            }
            Event::ExtensionProgress(request, current, percent) => {
                if self.extension_preparation == Some(request) {
                    if let Some(progress) = &mut self.extension_progress {
                        progress.current = current;
                        progress.percent = percent;
                        self.publish_extensions(None);
                    }
                }
            }
            Event::ExtensionPrepared(request, result) => {
                if self.extension_preparation != Some(request) { return; }
                self.extension_preparation = None;
                self.extension_progress = None;
                match result {
                    Ok(prepared) => {
                        self.extension_preview = None;
                        self.extension_candidate = Some(prepared);
                        self.emit_extensions(None, None);
                    }
                    Err(error) => self.emit_extensions(None, Some(error)),
                }
            }
            Event::ExtensionBackground(popup, rect, image) => {
                if self.extension_popup.as_ref().is_some_and(|active| active.ticket == popup) {
                    self.emit(json!({
                        "type": "extensionBackground", "image": image,
                        "rect": {"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height},
                    }));
                }
            }
            Event::ExtensionView(ticket, event) => {
                use crate::extension_view::Event as ViewEvent;
                let Some(extension) = self.extension_view.as_ref().filter(|view| view.ticket == ticket) else { return };
                match event {
                    ViewEvent::Loaded => {
                        if extension.fit_content {
                            self.measure_extension_view();
                        } else {
                            self.update_extension_size(None);
                        }
                    }
                    ViewEvent::Measured(size) => self.update_extension_size(size),
                    ViewEvent::Failed => {
                        self.extension_view.take();
                        self.emit(json!({"type":"extensionView","phase":"error"}));
                    }
                    ViewEvent::Close => self.close_extension_menu(),
                    ViewEvent::Link(url) => {
                        let command = if model::is_extension_page(&url) {
                            Command::OpenExtensionTab { url }
                        } else {
                            Command::New { url }
                        };
                        self.command(command, Some(event_loop));
                    }
                }
            }
            Event::PermissionsChanged => {}, // Wake the event loop so about_to_wait reconciles once.
            Event::ExternalUrls(urls) => {
                // A second launch also sends this event when there are no URLs.
                self.show_main_window();
                if let Some(window) = &self.window { window.set_minimized(false); window.focus_window(); }
                self.external_urls.extend(urls.into_iter().take(32usize.saturating_sub(self.external_urls.len())));
                self.open_external_urls(Some(event_loop));
            }
            Event::ImportSources(sources) => {
                self.import_sources = sources;
                self.import_busy = false;
                self.emit(json!({"type":"importState","importBusy":false,"importSources":self.import_sources}));
            }
            Event::ImportRead(batches) => {
                // Imports commit their own session in the same transaction.
                // Complete older background snapshots before that transaction.
                self.flush_session();
                let has_history = batches.iter().any(|batch| !batch.history.is_empty());
                for batch in batches {
                    if let Err(e) = self.storage.import_batch(&mut self.state, batch) { self.error(e); }
                }
                self.import_busy = false;
                self.publish();
                self.emit(json!({"type":"importState","importBusy":false}));
                if has_history {
                    self.history_search.invalidate();
                    self.emit(json!({"type":"historyChanged"}));
                }
            }
            Event::SplitResize => {
                self.receive_split_resize();
            }
            Event::SidebarResize => self.receive_sidebar_resize(),
            Event::SplitExited(ticket) => {
                if let Some(exit) = self.split_exit.as_mut().filter(|exit| exit.ticket == ticket) {
                    exit.departed = true;
                    if let Some(page) = self.pages.get(&exit.departing) {
                        if let Err(error) = page.set_visible(false) { eprintln!("Rove split exit: {error}"); }
                        page.resize_surface.end();
                    }
                    self.recover_split_exit();
                }
            }
            Event::Layout => {
                if let Some(layout) = self.pending_layout.take() {
                    self.command(Command::Layout { primary: layout.primary, secondary: layout.secondary, sidebar: layout.sidebar, viewport: layout.viewport, live_resize: layout.live_resize, sidebar_motion: layout.sidebar_motion }, Some(event_loop));
                }
            }
            Event::PageFullscreen(id, hwnd, entered) => {
                if let Err(error) = self.page_fullscreen_changed(id, hwnd, entered) {
                    let _ = self.restore_page_window(true).and_then(|_| self.sync_layout());
                    self.error(error);
                }
            }
            Event::DataCleared(kind, hwnd, ok) => {
                let Some(clear) = &mut self.data_clear else { return; };
                if !clear.view.as_ref().is_some_and(|(pending, view)| *pending == kind && view.hwnd().0 as isize == hwnd) { return; }
                clear.view.take();
                self.report_data_clear(kind, ok);
                self.clear_next_browsing_data();
            }
            Event::UpdateChecked(task, _) | Event::DownloadProgress(task, _) | Event::UpdateDownloaded(task, _)
                if task.cancelled() => {}
            Event::DownloadProgress(_, report) => self.publish_update(report),
            Event::UpdateChecked(task, result) => match result {
                Ok(offer) => {
                    self.update_offer = Some(offer.clone());
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let result = offer.download(&task, |report| {
                            let _ = proxy.send_event(Event::DownloadProgress(task.clone(), report));
                        });
                        let _ = proxy.send_event(Event::UpdateDownloaded(task, result));
                    });
                }
                Err(report) => {
                    self.update_task = None;
                    self.updating = false;
                    self.publish_update(report);
                }
            },
            Event::UpdateProgress(report) => self.publish_update(report),
            Event::UpdateDownloaded(_, result) => {
                self.update_task = None;
                self.updating = false;
                match result {
                    Ok(update) => {
                        let report = update.report.clone();
                        self.downloaded_update = Some(update);
                        self.publish_update(report);
                        if (self.state.sidebar_collapsed || self.state.settings.horizontal_tabs)
                            && !self.state.active().is_some_and(|tab| tab.url == "rove://settings/about") {
                            self.toast("更新已下载并校验，确认后重启安装。", Some("updateReady"));
                        }
                    }
                    Err(report) => self.publish_update(report),
                }
            }
            Event::UpdatePrepared(result) => {
                let report = match result {
                    Ok((update, mut report)) => {
                        let started = if self.flush_session() {
                            update.start(&self.state.settings.language)
                        } else {
                            Err("无法保存浏览会话，已取消更新。".into())
                        };
                        match started {
                            Ok(()) => {
                                self.publish_update(report);
                                event_loop.exit();
                                return;
                            }
                            Err(message) => {
                                report.phase = "error";
                                report.message = message;
                                report
                            }
                        }
                    }
                    Err(report) => report,
                };
                self.updating = false;
                self.publish_update(report);
            }
            Event::HistoryCleared(ok) => {
                if ok {
                    self.history_search.invalidate();
                    self.emit(json!({"type":"historyChanged","canUndo":false}));
                }
                self.report_data_clear(BrowsingDataKind::History, ok);
                self.clear_next_browsing_data();
            }
            Event::HistorySearch(request, result) => {
                let ticket = request.ticket();
                if self.history_search.complete(request) {
                    match (ticket, result) {
                        (None, Ok(entries)) => self.emit(json!({"type":"history","entries":entries})),
                        (Some(ticket), Ok(entries)) => self.emit(json!({"type":"history","ticket":ticket,"entries":entries})),
                        (_, Err(error)) => self.error(error),
                    }
                }
            }
            Event::HistoryPage(ticket, result) => match result {
                Ok(page) => self.emit(json!({"type":"historyPage","requestId":ticket,"historyPage":page})),
                Err(error) => {
                    eprintln!("Rove history: {error}");
                    self.emit(json!({"type":"historyPage","requestId":ticket}));
                }
            },
            Event::HistoryEdited(ticket, result) => match result {
                Ok((changed, can_undo)) => {
                    self.emit(json!({"type":"historyEdit","requestId":ticket,"ok":true}));
                    if changed {
                        self.history_search.invalidate();
                        self.emit(json!({"type":"historyChanged","canUndo":can_undo}));
                    }
                }
                Err(error) => {
                    eprintln!("Rove history: {error}");
                    self.emit(json!({"type":"historyEdit","requestId":ticket,"ok":false}));
                }
            },
            Event::PreviewNavigation(id, epoch, stage) => {
                use crate::preview::Navigation;
                if let Some(render) = self.preview_renders.get_mut(&id).filter(|p| p.epoch == epoch) {
                    let now = Instant::now();
                    match stage {
                        Navigation::Started => {
                            self.preview_captures.cancel(&id);
                            render.loading = true;
                            render.next_capture = None;
                            render.load_deadline.get_or_insert(now + crate::thumbnails::PREVIEW_LOAD_TIMEOUT);
                        }
                        Navigation::DomReady => {
                            if !render.error_page.is_failed() {
                                render.next_capture = Some(now + crate::thumbnails::PREVIEW_SETTLE);
                            }
                        }
                        Navigation::Completed => {
                            render.loading = false;
                            render.load_deadline = None;
                            let settle = if render.error_page.is_failed() {
                                crate::thumbnails::SETTLE
                            } else {
                                crate::thumbnails::PREVIEW_SETTLE
                            };
                            render.next_capture = Some(now + settle);
                        }
                    }
                }
            }
            Event::PreviewThumbnail { id, epoch, ticket, fully_loaded, image } => {
                if !self.preview_captures.complete(&id, ticket) { return; }
                if let Some(render) = self.preview_renders.get(&id).filter(|p| p.epoch == epoch) {
                    if let Some(image) = image {
                        self.publish_thumbnail(id, render.source.clone(), image, fully_loaded);
                    } else if fully_loaded && self.thumbnails.image(&id).is_none() {
                        self.emit(json!({"type":"tabPreviewUnavailable","id":id}));
                    }
                }
            }
            Event::Thumbnail { id, url, version, ticket, image } => {
                if !self.tab_captures.complete(&id, ticket) { return; }
                let valid = self
                    .pages
                    .get(&id)
                    .is_some_and(|p| p.url == url && p.thumbnail_version == version);
                if valid {
                    if let Some(image) = image {
                        self.publish_thumbnail(id, url, image, true);
                    }
                }
                self.pump_thumbnails();
            }
            Event::Suggestions(ticket, items) => {
                self.emit(json!({"type":"suggestions","ticket":ticket,"suggestions":items}));
            }
            Event::ReadAloudText(ticket, text) => {
                let Some(session) = self.read_aloud.as_ref() else { return; };
                if ticket != self.read_aloud_ticket || session.playback.is_some() { return; }
                if !self.read_aloud_source_valid(session) {
                    self.stop_read_aloud();
                    return;
                }
                let speech = text.as_ref().map_or(Ok(None), |text| {
                    crate::read_aloud::Speech::start(text, self.state.settings.read_aloud_rate)
                });
                match speech {
                    Ok(Some(speech)) => {
                        if let Some(session) = &mut self.read_aloud {
                            session.playback = Some(speech);
                            session.deadline = Instant::now() + Duration::from_millis(250);
                        }
                        self.publish_read_aloud();
                    }
                    Ok(None) => self.read_aloud_failed("当前网页没有可朗读的文本。"),
                    Err(_) => self.read_aloud_failed(crate::read_aloud::PLAYBACK_ERROR),
                }
            }
            Event::ReaderAvailable(id, url, available) => {
                if self.state.tabs.iter().any(|t| t.id == id && t.url == url && !t.loading) {
                    self.reader_available.insert(id, available); self.publish_reader();
                }
            }
            Event::ReaderReady(ticket) => {
                if self.reader.as_ref().is_some_and(|r| r.ticket == ticket && !r.ready) {
                    self.animate_reader(true);
                }
            }
            Event::ReaderMotionDone(ticket, opening) => {
                if self.reader.as_ref().is_some_and(|r| r.ticket == ticket && r.transitioning && r.closing != opening) {
                    if opening {
                        if let Some(reader) = self.reader.as_mut() { reader.transitioning = false; }
                        if let Err(e) = self.sync_layout() { self.error(e); }
                    } else {
                        self.close_reader();
                        if let Err(e) = self.sync() { self.error(e); }
                        self.focus_page_or_ui();
                    }
                }
            }
            Event::ReaderMotionFailed(ticket) => {
                if self.reader.as_ref().is_some_and(|r| r.ticket == ticket && r.transitioning) {
                    self.close_reader();
                    if let Err(e) = self.sync() { self.error(e); }
                    self.focus_page_or_ui();
                }
            }
            Event::ReaderResources(ticket, attempt) => {
                if let Some(reader) = self.reader.as_ref().filter(|r| r.ticket == ticket && !r.closing) {
                    if let Some(page) = self.pages.get(&reader.id) {
                        let proxy = self.proxy.clone();
                        let _ = page.view.evaluate_script_with_callback(&crate::reader::resources_script(attempt == 0), move |value| {
                            if attempt < 95 && serde_json::from_str::<u64>(&value).unwrap_or(0) > 0 {
                                let proxy = proxy.clone();
                                std::thread::spawn(move || {
                                    std::thread::sleep(Duration::from_millis(100));
                                    let _ = proxy.send_event(Event::ReaderResources(ticket, attempt + 1));
                                });
                            }
                        });
                    }
                }
            }
            Event::ReaderArticle(id, url, epoch, article) => {
                if self.reader_request.as_ref() != Some(&(id.clone(), url.clone(), epoch)) { return; }
                self.reader_request = None;
                if !self.state.visible_tab(&id) || !self.state.tabs.iter().any(|t| t.id == id && t.url == url) {
                    self.publish_reader(); return;
                }
                match article {
                    Some(article) => if let Err(e) = self.show_reader(id, url, article) { self.error(e); },
                    None => self.toast("此页面没有可提取的正文", None),
                }
                self.publish_reader();
            }
            Event::ReaderDeadline(epoch) => {
                if let Some((id, _, current)) = self.reader_request.clone() {
                    if current == epoch && self.state.visible_tab(&id) {
                        if let Some(page) = self.pages.get(&id) {
                            let url = page.url.clone();
                            self.reader_request = Some((id.clone(), url.clone(), epoch));
                            self.start_reader_extract(&id, &url, epoch);
                        }
                    }
                }
            }
            Event::ReaderLink(id, url) => {
                if self.reader.as_ref().is_some_and(|r| r.id == id) {
                    self.close_reader();
                    self.command(Command::Navigate { url, id: Some(id) }, Some(event_loop));
                }
            }
            Event::FindMatches(generation, pane, count, active) => {
                if self.find_open.get() && generation == self.find_generation {
                    self.emit(json!({"type":"findMatches","findPane":pane,"count":count,"active":active}));
                }
            }
            Event::ChoosePageSavePath => {
                let Some(save) = &self.page_save else { return; };
                let Some(owner) = self.window_hwnd() else {
                    self.page_save.take();
                    return;
                };
                if let Err(error) = save.choose_path(owner, &self.state.settings.language) {
                    self.toast(&format!("无法另存网页：{error}"), None);
                }
            }
            Event::PageSaveFinished(result) => {
                self.page_save.take();
                match result {
                    Ok(true) => self.toast("网页已保存", None),
                    Ok(false) => {}
                    Err(error) => self.toast(&error, None),
                }
            }
            Event::PageScreenshotReady(ticket, result) => self.finish_screenshot(ticket, result),
            Event::Zoom(id, hwnd, factor) => self.page_zoom_changed(&id, hwnd, factor),
            Event::MediaControlFinished(id, ticket, outcome) => {
                self.emit(json!({"type":"mediaResult","id":id,"ticket":ticket,"mediaOutcome":outcome}));
                if matches!(
                    outcome,
                    crate::site::MediaOutcome::Unavailable | crate::site::MediaOutcome::Blocked
                ) {
                    let message = match self.state.settings.language.as_str() {
                        "en" => "This player couldn’t be controlled from the sidebar",
                        "zh-TW" => "無法從側欄控制此播放器",
                        _ => "无法从侧栏控制此播放器",
                    };
                    self.toast(message, None);
                }
            }
            Event::NowPlayingDetails(id, ticket, details) => {
                self.emit(json!({"type":"nowPlayingDetails","id":id,"ticket":ticket,"mediaDetails":details}));
            }
            Event::Audio(id, hwnd, playing) => {
                if !self.owns_webview(&id, hwnd) { return; }
                if playing {
                    self.playing.insert(id.clone());
                } else {
                    self.playing.remove(&id);
                }
                // A page that starts playing sound must not stay suspended.
                if playing {
                    if self.pages.get(&id).is_some_and(Page::wake) {
                        self.emit(json!({"type":"sleep","id":id,"asleep":false}));
                    }
                }
                self.emit(json!({"type":"audio","id":id,"playing":playing}));
            }
            Event::SleepTick => self.sleep_pass(),
            Event::StorageWriteError(error) => self.error(format!("保存浏览数据失败：{error}")),
            Event::SleepDone(id, hwnd, slept) => {
                if self.page_with_handle(&id, hwnd).is_some() {
                    self.sleep_done(&id, slept);
                } else {
                    self.pump_sleep();
                }
            }
            Event::DownloadsChanged { persist } => {
                if persist {
                    self.save_downloads();
                }
                self.publish_downloads(persist);
            }
            Event::DownloadThumbnails(images) => {
                self.loading_download_thumbnails = false;
                let downloads = self.downloads.borrow();
                let images: std::collections::HashMap<_, _> = images.into_iter()
                    .filter(|(id, _)| downloads.get(id).is_some()).collect();
                self.emit(json!({"type":"downloadThumbnails","images":images}));
            }
            Event::DownloadFilesChecked(results) => {
                self.checking_files.set(false);
                if self.downloads.borrow_mut().apply_file_checks(results) {
                    self.publish_downloads(false);
                }
                if self.recheck_files.replace(false) {
                    self.check_download_files();
                }
            }
            Event::DownloadStarted => {
                // A small/cached download may already be complete by the time
                // its handlers are registered; events do not replay old states.
                self.refresh_downloads();
                self.save_downloads();
            }
            Event::Command(c) => self.command(c, Some(event_loop)),
            Event::PeekRequest(source, url, point) => {
                let eligible = self
                    .state
                    .active()
                    .is_some_and(|t| t.id == source || t.split_with.as_ref() == Some(&source))
                    || self.peek.as_ref().is_some_and(|p| p.tab.id == source);
                if eligible {
                    let origin = self.peek_origin(&source, point);
                    if let Err(e) = self.open_peek(&url, origin) {
                        self.error(e)
                    }
                }
            }
            Event::PeekSurface(id, ticket, image) => {
                if let Some(p) = self
                    .peek
                    .as_mut()
                    .filter(|p| p.tab.id == id && p.ticket == ticket)
                {
                    if image.is_some() {
                        p.surface = image.clone();
                    }
                    if p.phase == PeekPhase::Closing {
                        if p.surface_sent {
                            return;
                        }
                        p.surface_sent = true;
                        let image = p.surface.clone();
                        self.emit(
                            json!({"type":"peekSurface","id":id,"ticket":ticket,"surface":image}),
                        );
                    } else if p.phase == PeekPhase::Opening && image.is_some() {
                        self.emit(
                            json!({"type":"peekSurface","id":id,"ticket":ticket,"surface":image}),
                        );
                    }
                }
            }
            Event::Shortcut(key, shift, source) => self.shortcut(key, shift, source),
            Event::Open(id, url) => self.command(Command::OpenAfter { id, url }, Some(event_loop)),
            Event::WebPopupRequested => {
                let request = self.web_popup_inbox.borrow_mut().pop_front();
                if let Some(request) = request {
                    if let Err(error) = self.open_web_popup(request) { self.error(error); }
                }
            }
            Event::OpenApp(request) => {
                self.sync_permissions();
                if !request.live() || self.external_app.is_some() || self.peek.is_some()
                    || !self.state.visible_tab(&request.tab) || self.quit_pending
                {
                    return;
                }
                // The prompt is drawn in Rove's chrome, not in a fullscreen page.
                if self.fullscreen_page.as_ref().is_some_and(|(tab, _)| tab == &request.tab) {
                    if let Err(error) = self.restore_page_window(true).and_then(|_| self.sync_layout()) {
                        self.error(error);
                        return;
                    }
                }
                if self.permission_pane(&request.tab).is_some() {
                    let app = crate::external_uri::handler_name(request.url.scheme());
                    self.external_app = Some((request, app));
                    self.sync_permissions();
                }
            }
            Event::RecoverWebViews => {} // Wake the loop even when no commands are pending.
            Event::Title(id, hwnd, mut title) => {
                if !self.owns_webview(&id, hwnd) { return; }
                if let Some((end, _)) = title.char_indices().nth(512) {
                    title.truncate(end);
                }
                if let Some(p) = self.peek.as_mut().filter(|p| p.tab.id == id) {
                    if p.tab.title != title {
                        p.tab.title = title;
                        self.publish_peek();
                    }
                    return;
                }
                if let Some(t) = self.state.tabs.iter_mut().find(|t| t.id == id && model::is_tab_page(&t.url)) {
                    // The new URL can have the same title as the previous page.
                    let failed = self.pages.get(&id).is_some_and(|p| p.error_page.is_failed());
                    if !failed && self.state.settings.remember_history && model::is_web(&t.url) {
                        self.session_writer.update_history_title(&title, &t.url);
                    }
                    if t.title != title {
                        t.title = title;
                        self.publish();
                        self.save();
                    }
                }
            }
            Event::HistoryChanged(id, hwnd) => {
                if let Some(page) = self.page_with_handle(&id, hwnd) {
                    page.sync_page_motion(self.state.settings.reduce_motion);
                }
            }
            Event::Load(id, hwnd, phase) => {
                let Some(page) = self.page_with_handle(&id, hwnd) else { return; };
                let (url, loading) = match phase {
                    PageLoad::Started => {
                        if self.page_screenshot.as_ref().is_some_and(|request| request.id == id && request.hwnd.0 as isize == hwnd) {
                            self.page_screenshot.take();
                            self.toast("网页已切换，请重新截图", None);
                        }
                        if let Some(peek) = self.peek.as_mut().filter(|peek| peek.tab.id == id) {
                            peek.tab.loading = true;
                            self.publish_peek();
                        } else if let Some(tab) = self.state.tabs.iter_mut()
                            .find(|tab| tab.id == id && model::is_tab_page(&tab.url) && !tab.loading)
                        {
                            tab.loading = true;
                            self.publish();
                        }
                        return;
                    }
                    PageLoad::Content(url) => (url, true),
                    PageLoad::Finished(url) => {
                        page.sync_page_motion(self.state.settings.reduce_motion);
                        (url, false)
                    }
                };
                if loading {
                    if self.read_aloud.as_ref().is_some_and(|session| session.id == id) {
                        self.stop_read_aloud();
                    }
                    if self.page_menu.as_ref().is_some_and(|request| {
                        self.page_with_handle(&id, request.source.0 as isize).is_some()
                    }) {
                        self.close_page_menu();
                    }
                    if let Some((pending_id, pending_url, _)) = self.reader_request.as_mut() {
                        if pending_id == &id { *pending_url = url.clone(); }
                    }
                    if self.reader.as_ref().is_some_and(|r| r.id == id) { self.close_reader(); }
                    self.reader_available.remove(&id);
                    self.publish_reader();
                }
                let failed = self.pages.get(&id).is_some_and(|p| p.error_page.is_failed());
                // A different document in the page the bar searched ends the
                // session. The same page's own first load does not: the bar may
                // open while that document is still arriving.
                if loading
                    && self.find.iter().any(|(_, session)| {
                        session.target_id == id && session.target_url != url
                    })
                {
                    self.close_find(true);
                }
                let desired_zoom = self.site_zoom_for(&url);
                if let Some(p) = self.peek.as_mut().filter(|p| p.tab.id == id) {
                    p.tab.loading = loading;
                    if model::is_web(&url) {
                        // A page on another site must not keep the last site's icon.
                        if !crate::favicon::same_origin(&p.tab.url, &url) {
                            p.tab.favicon = None;
                        }
                        p.tab.url = url.clone();
                        p.page.url = url;
                        if loading {
                            p.page.restore_zoom(p.tab.zoom.unwrap_or(desired_zoom));
                        }
                    }
                    self.publish_peek();
                    if loading { self.emit_active_zoom(); }
                    self.capture_opening_surface();
                    return;
                }
                if loading {
                    self.invalidate_thumbnail(&id);
                }
                if let Some(t) = self.state.tabs.iter_mut().find(|t| t.id == id && model::is_tab_page(&t.url)) {
                    t.loading = loading;
                    if model::is_tab_page(&url) {
                        // A page on another site must not keep the last site's icon.
                        if !crate::favicon::same_origin(&t.url, &url) {
                            t.favicon = None;
                        }
                        t.url = url.clone();
                        if let Some(p) = self.pages.get_mut(&id) {
                            p.url = url.clone();
                            if loading {
                                p.restore_zoom(t.zoom.unwrap_or(desired_zoom));
                            }
                        }
                    }
                    if !loading && !failed && self.state.settings.remember_history && model::is_web(&t.url) {
                        self.session_writer.visit(&t.title, &t.url);
                    }
                }
                self.publish();
                if loading && self.peek.is_none() && self.state.active_tab == id {
                    self.emit_active_zoom();
                }
                if !loading {
                    if !failed && self.state.settings.autofill {
                        if let Some(page) = self.pages.get(&id) {
                            if let Some(origin) = crate::import::origin(&page.url) {
                                let logins = self.storage.imported_logins(&origin);
                                if !logins.is_empty() { let _ = page.view.evaluate_script(&crate::passwords::fill_script(&origin, &logins, &self.state.settings.language)); }
                            }
                        }
                    }
                    // The page may have started or stopped sound while loading,
                    // before the audio change handler was registered for it.
                    if let Some(page) = self.pages.get(&id) {
                        if let Ok(playing) = crate::site::is_playing_audio(&page.view) {
                            self.emit(json!({"type":"audio","id":id,"playing":playing}));
                        }
                    }
                    self.probe_reader(&id, &url);
                    if let Some((pending_id, pending_url, epoch)) = self.reader_request.clone() {
                        if pending_id == id && pending_url == url { self.start_reader_extract(&id, &url, epoch); }
                    }
                    self.save();
                    if self.pages.contains_key(&id) {
                        self.schedule_tab_capture();
                    }
                }
            }
            Event::Source(id, hwnd, url, new_document) => {
                if !self.owns_webview(&id, hwnd) { return; }
                if !new_document {
                    if let Some(page) = self.page_with_handle(&id, hwnd) {
                        page.renderer.same_document(&url);
                    }
                }
                if self.codex_grant.as_ref().is_some_and(|grant| grant.tab == id && !grant.allows(&id, &url)) {
                    self.stop_codex_share();
                }
                if self.read_aloud.as_ref().is_some_and(|session| session.id == id && (new_document || session.url != url)) {
                    self.stop_read_aloud();
                }
                if self.reader.as_ref().is_some_and(|r| r.id == id && r.url != url) { self.close_reader(); }
                let source_changed = self.pages.get(&id).is_some_and(|p| p.url != url);
                if source_changed && self.extension_menu_tab() == Some(id.as_str()) {
                    self.close_extension_menu();
                }
                if source_changed { self.reader_available.remove(&id); self.publish_reader(); }
                if let Some(p) = self.peek.as_mut().filter(|p| p.tab.id == id) {
                    if model::is_web(&url) {
                        if !crate::favicon::same_origin(&p.tab.url, &url) {
                            p.tab.favicon = None;
                        }
                        p.tab.url = url.clone();
                        p.page.url = url;
                        self.publish_peek();
                    }
                    return;
                }
                if model::is_tab_page(&url) {
                    if self.pages.get(&id).is_some_and(|p| p.url != url) {
                        self.invalidate_thumbnail(&id);
                    }
                    if let Some(t) = self.state.tabs.iter_mut().find(|t| t.id == id && model::is_tab_page(&t.url)) {
                        if !crate::favicon::same_origin(&t.url, &url) {
                            t.favicon = None;
                        }
                        t.url = url.clone();
                        if source_changed && !new_document && !t.loading && self.state.settings.remember_history
                            && model::is_web(&url) && self.pages.get(&id).is_some_and(|page| !page.error_page.is_failed())
                        {
                            self.session_writer.visit(&t.title, &url);
                        }
                    }
                    if let Some(p) = self.pages.get_mut(&id) {
                        p.url = url.clone();
                    }
                    if source_changed { self.probe_reader(&id, &url); }
                    self.publish();
                }
            }
            Event::Favicon(id, page_url, icon) => {
                if let Some(p) = self.peek.as_mut().filter(|p| p.tab.id == id) {
                    if p.tab.url == page_url && p.tab.favicon.as_ref() != Some(&icon) {
                        p.tab.favicon = Some(icon);
                        self.publish_peek();
                    }
                    return;
                }
                if self.state.cache_favicon(&id, &page_url, icon) {
                    self.save();
                    self.publish();
                }
            }
            Event::FaviconLinks(id, page_url, links) => self.start_site_icon(id, page_url, links),
            Event::SiteIcon(id, page_url, icon) => {
                let Some(origin) = crate::favicon::origin_of(&page_url) else { return };
                let Some(icon) = self.site_icons.finish(&origin, icon) else { return };
                if let Some(p) = self
                    .peek
                    .as_mut()
                    .filter(|p| p.tab.id == id && crate::favicon::same_origin(&p.tab.url, &page_url))
                {
                    if p.tab.favicon.as_ref() != Some(&icon) {
                        p.tab.favicon = Some(icon);
                        self.publish_peek();
                    }
                    return;
                }
                if self.state.cache_page_icon(&id, &page_url, icon) {
                    self.save();
                    self.publish();
                }
            }
            Event::IconsRefreshed(items) => {
                if items.is_empty() {
                    // The one-time refresh finished: remembered only when it found
                    // real icons, so an offline first launch tries again next time.
                    if self.icon_refresh_found {
                        self.icon_refresh_found = false;
                        self.state.mark_icons_upgraded();
                        self.save();
                    }
                    return;
                }
                let mut fetched = Vec::new();
                for (origin, icon) in items {
                    if let Some(icon) = self.site_icons.finish(&origin, icon) {
                        fetched.push((origin, icon));
                    }
                }
                // One publish for the whole batch: the state carries every icon.
                let mut changed = false;
                for (origin, icon) in fetched {
                    changed |= self.state.cache_site_icon(&origin, icon);
                }
                self.icon_refresh_found |= changed;
                if changed {
                    self.save();
                    self.publish();
                }
            }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.recover_webviews();
        match event {
            WindowEvent::Focused(true) => {
                // Let Windows finish activating the window and assigning focus
                // before deciding whether a WebView needs to receive it.
                let _ = self.proxy.send_event(Event::RestoreKeyboardFocus);
                self.publish_default_browser();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                if self.state.settings.workspace_number_hints && modifiers.state().control_key() {
                    self.workspace_hint_tracking = true;
                }
            }
            WindowEvent::Focused(false) => {
                self.workspace_hint_tracking = false;
                self.set_workspace_hints(false);
                self.close_page_menu();
                self.end_tab_switcher();
                self.close_extension_menu();
                self.emit(json!({"type":"windowDeactivated"}));
                self.dismiss_tab_preview();
            }
            WindowEvent::CloseRequested => {
                if !self.confirm_quit() { return; }
                self.save();
                event_loop.exit()
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.remember_window_size();
                self.close_page_menu();
                self.finish_split_resize();
                self.sidebar_expected_width = None;
                self.dismiss_tab_preview();
                // Keep the last usable shell and page viewport until restore.
                if self.minimized_mcp_tab() { return; }
                self.resize_page_slots();
                // sync_layout includes page bounds and viewport synchronization.
                // Run it once, before the shell and caption do their own work.
                if let Err(e) = self.sync_layout() { self.error(e); }
                if let Err(e) = self.update_window_frame() {
                    self.error(e);
                }
                if let (Some(ui), Some(w)) = (&self.ui, &self.window) {
                    if let Some(popup) = &self.popup { let _ = popup.set_bounds(wry::Rect { position: LogicalPosition::new(0, 0).into(), size: w.inner_size().into() }); }
                    let _ = ui.set_bounds(wry::Rect {
                        position: LogicalPosition::new(0, 0).into(),
                        size: w.inner_size().into(),
                    });
                    if let Some(caption) = &self.caption {
                        if let Err(e) = caption.refresh(w.scale_factor()) {
                            self.error(e);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.sync_permissions();
        self.reconcile_codex_share();
        // Publish the latest state once after draining this turn's events.
        if self.pending_publish.replace(false) {
            let message = self.state_publisher.message(&mut self.state);
            self.emit(message);
        }
        if self.next_session_save.is_some_and(|due| Instant::now() >= due) {
            self.next_session_save = None;
            self.session_writer.save(self.state.clone());
        }
        if !self.download_ops.borrow().is_empty() {
            let now = Instant::now();
            if self.next_download_poll.is_none_or(|due| now >= due) {
                // StateChanged is the fast path; reconcile the actual engine
                // state as well so a missed notification cannot strand a row.
                self.refresh_downloads();
                self.next_download_poll = Some(Instant::now() + Duration::from_secs(1));
            }
        }
        if self.download_ops.borrow().is_empty() {
            self.next_download_poll = None;
        }
        if self.extension_view.as_ref().and_then(|view| view.next_measure).is_some_and(|due| Instant::now() >= due) {
            self.measure_extension_view();
        }
        let next_screenshot_card = self.advance_screenshot_card();
        let now = Instant::now();
        if self.page_screenshot.as_ref().is_some_and(|request| now >= request.deadline) {
            self.page_screenshot.take();
            self.toast("无法截取网页", None);
        }
        // Layout is coalesced separately from Presented. Check both after
        // draining events so either can arrive first.
        if let Some(startup) = &self.startup {
            let layout_ready = !self.state.onboarding.completed || (self.primary.width > 0. && self.primary.height > 0.);
            if startup.should_show(now, self.ready, layout_ready) {
                self.show_main_window();
            }
        }
        let next_tab_switcher = self.advance_tab_switcher(now);
        let next_workspace_hint = self.advance_workspace_hints(now);
        let next_read_aloud = self.advance_read_aloud(now);
        let next_navigation = self.advance_navigation(now);
        self.advance_thumbnail_work(now);
        let due = self.next_download_poll.into_iter().chain(self.next_session_save)
            .chain(self.startup.as_ref().map(|startup| startup.deadline))
            .chain(next_tab_switcher)
            .chain(next_workspace_hint)
            .chain(next_read_aloud)
            .chain(next_navigation)
            .chain(next_screenshot_card)
            .chain(self.page_screenshot.as_ref().map(|request| request.deadline))
            .chain(self.extension_view.as_ref().and_then(|view| view.next_measure))
            .chain(self.next_tab_capture)
            .chain(self.tab_captures.next_deadline()).chain(self.preview_captures.next_deadline())
            .chain(self.preview_renders.values().filter_map(|render| render.load_deadline))
            .chain(self.preview_renders.iter().filter_map(|(id, render)| {
                render.next_capture.filter(|_| !self.preview_captures.contains(id))
            }))
            .min();
        event_loop.set_control_flow(due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if self.window.is_some() && self.startup.is_none() {
            self.remember_window_size();
            if let Err(error) = self.storage.save_window_size(self.window_size) {
                eprintln!("Rove window size: {error}");
            }
        }
        self.read_aloud.take();
        self.read_aloud_announcement.take();
        self.agent_tabs.take();
        self.permissions.inbox.take();
        self.permissions.waiting.clear();
        self.page_save.take();
        self.screenshot_card.take();
        self.tab_captures.clear();
        self.preview_captures.clear();
        self.glass_backdrop = None;
        self.flush_session();
        self.save_downloads();
    }
}
fn page_source(view: &ICoreWebView2) -> windows::core::Result<String> {
    let mut value = PWSTR::null();
    unsafe { view.Source(&mut value)?; }
    Ok(take_pwstr(value))
}

fn register_page_loading(
    view: &WebView,
    id: String,
    proxy: EventLoopProxy<Event>,
    renderer: Rc<recovery::Renderer>,
) -> windows::core::Result<()> {
    if let Err(error) = renderer.watch(view) {
        eprintln!("Rove WebView2 document monitor: {error}");
    }
    let starting_renderer = renderer.clone();
    let core = view.webview();
    let hwnd = view.hwnd().0 as isize;
    let content_renderer = renderer.clone();
    let emit = move |phase| { let _ = proxy.send_event(Event::Load(id.clone(), hwnd, phase)); };
    let emit_start = emit.clone();
    let emit_content = emit.clone();
    let mut token = 0;
    unsafe {
        // Navigation starts before content arrives. Redirects reuse the same ID,
        // and an older navigation can complete while a newer one is pending.
        core.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut canceled = BOOL::default();
                args.Cancel(&mut canceled)?;
                if !canceled.as_bool() {
                    let mut id = 0;
                    args.NavigationId(&mut id)?;
                    let mut uri = PWSTR::null();
                    let mut redirected = BOOL::default();
                    args.IsRedirected(&mut redirected)?;
                    args.Uri(&mut uri)?;
                    if starting_renderer.starting(id, &take_pwstr(uri), redirected.as_bool()) {
                        emit_start(PageLoad::Started);
                    }
                }
            }
            Ok(())
        })), &mut token)?;
        core.add_ContentLoading(&ContentLoadingEventHandler::create(Box::new(move |sender, args| {
            if let (Some(sender), Some(args)) = (sender, args) {
                let mut id = 0;
                args.NavigationId(&mut id)?;
                let url = page_source(&sender).unwrap_or_default();
                if content_renderer.committed(id, &url) {
                    emit_content(PageLoad::Content(url));
                }
            }
            Ok(())
        })), &mut token)?;
        core.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            if let (Some(sender), Some(args)) = (sender, args) {
                let mut id = 0;
                args.NavigationId(&mut id)?;
                if renderer.finished(id) {
                    emit(PageLoad::Finished(page_source(&sender).unwrap_or_default()));
                }
            }
            Ok(())
        })), &mut token)?;
    }
    Ok(())
}

fn register_page_events(
    view: &WebView,
    id: String,
    proxy: EventLoopProxy<Event>,
    shared: PageShared,
    navigation: Rc<NavigationPolicy>,
    settings: Rc<RefCell<crate::settings::Settings>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let fullscreen = Rc::new(Cell::new(false));
    register_accelerators(view, proxy.clone(), shared.find_open.clone(), shared.peek_visible.clone(), shared.downloads_open.clone(), shared.tab_switching.clone(), settings.clone(), Some(fullscreen.clone()))?;
    let mut token = 0;
    let fullscreen_id = id.clone();
    let hwnd = view.hwnd().0 as isize;
    let fullscreen_proxy = proxy.clone();
    let history_id = id.clone();
    let history_proxy = proxy.clone();
    let history = webview2_com::HistoryChangedEventHandler::create(Box::new(move |_, _| {
        let _ = history_proxy.send_event(Event::HistoryChanged(history_id.clone(), hwnd));
        Ok(())
    }));
    unsafe { view.webview().add_HistoryChanged(&history, &mut token)?; }
    let title_id = id.clone();
    let title_proxy = proxy.clone();
    let title = webview2_com::DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            let mut title = PWSTR::null();
            unsafe { sender.DocumentTitle(&mut title)?; }
            let _ = title_proxy.send_event(Event::Title(title_id.clone(), hwnd, take_pwstr(title)));
        }
        Ok(())
    }));
    unsafe {
        view.webview().add_DocumentTitleChanged(&title, &mut token)?;
    }
    let fullscreen_changed = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            let mut entered = BOOL::default();
            unsafe { sender.ContainsFullScreenElement(&mut entered)?; }
            fullscreen.set(entered.as_bool());
            let _ = fullscreen_proxy.send_event(Event::PageFullscreen(fullscreen_id.clone(), hwnd, entered.as_bool()));
        }
        Ok(())
    }));
    unsafe { view.webview().add_ContainsFullScreenElementChanged(&fullscreen_changed, &mut token)?; }
    let download_downloads = shared.downloads.clone();
    let download_ops = shared.download_ops.clone();
    let download_sources = shared.download_sources.clone();
    let download_source = id.clone();
    let save_path = shared.save_path.clone();
    let download_proxy = proxy.clone();
    let download = DownloadStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            unsafe {
                // Wry sets Handled first. Allow WebView2 to show its own
                // download dialog, including file safety decisions.
                args.SetHandled(false)?;
                let mut suggested = PWSTR::null();
                args.ResultFilePath(&mut suggested)?;
                let mut path = PathBuf::from(take_pwstr(suggested));
                // WebView2's PDF viewer saves through DownloadStarting. Its
                // explicit Save As path takes precedence over the default folder.
                let explicit = save_path.take_matching(&path);
                if !explicit {
                    let settings = settings.borrow();
                    let configured = std::path::Path::new(&settings.download_folder);
                    let configured = (!settings.download_folder.is_empty()).then_some(configured);
                    match crate::download_organization::destination(&path, configured, settings.organize_downloads) {
                        Ok(Some(destination)) => {
                            args.SetResultFilePath(&HSTRING::from(destination.as_os_str()))?;
                            path = destination;
                        }
                        Ok(None) => {},
                        Err(()) => { args.SetCancel(true)?; return Ok(()); }
                    }
                }
                // Keep the download history in sync with the native operation.
                let operation = args.DownloadOperation()?;
                let mut uri = PWSTR::null();
                operation.Uri(&mut uri)?;
                let url = take_pwstr(uri);
                let mut total = 0i64;
                let _ = operation.TotalBytesToReceive(&mut total);
                let mut received = 0i64;
                let _ = operation.BytesReceived(&mut received);
                let id = uuid::Uuid::new_v4().to_string();
                let filename = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "download".into());
                download_downloads.borrow_mut().insert(DownloadItem {
                    id: id.clone(),
                    url,
                    path: path.to_string_lossy().into_owned(),
                    filename,
                    received: received.max(0) as u64,
                    total: total.max(0) as u64,
                    state: DownloadState::InProgress,
                    failure: None,
                    started: model::now_secs(),
                    finished: None,
                    exists: false,
                });
                download_ops.borrow_mut().insert(id.clone(), operation.clone());
                download_sources.borrow_mut().insert(id.clone(), download_source.clone());
                track_download(
                    &operation,
                    id,
                    download_downloads.clone(),
                    download_ops.clone(),
                    download_proxy.clone(),
                )?;
                let _ = download_proxy.send_event(Event::DownloadStarted);
            }
        }
        Ok(())
    }));
    unsafe { view.webview().cast::<ICoreWebView2_4>()?.add_DownloadStarting(&download, &mut token)?; }
    let p = proxy.clone();
    let source_id = id.clone();
    let nav = navigation.clone();
    let popup_inbox = Rc::downgrade(&shared.web_popup_inbox);
    let popup = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            unsafe {
                args.SetHandled(true)?;
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let url = take_pwstr(uri);
                let parsed = url::Url::parse(&url).ok();
                if let Some(owner) = parsed.as_ref().and_then(model::extension_id) {
                    let mut user = BOOL::default();
                    args.IsUserInitiated(&mut user)?;
                    if user.as_bool()
                        && url::Url::parse(&nav.current.borrow()).is_ok_and(|current| {
                            model::extension_id(&current) == Some(owner)
                        })
                        && crate::extension_view::requested_by_extension(&args, owner)
                    {
                        let _ = p.send_event(Event::Command(Command::OpenExtensionTab { url }));
                    }
                    return Ok(());
                }
                let blank = url.is_empty() || url == "about:blank";
                if !blank && !model::is_web(&url) {
                    let mut user = BOOL::default();
                    args.IsUserInitiated(&mut user)?;
                    if let Some(uri) = crate::external_uri::request(&url, user.as_bool()) {
                        let _ = p.send_event(Event::OpenApp(crate::external_uri::Request::new(
                            source_id.clone(), uri, &nav.current.borrow(), &nav.external_document,
                        )));
                    }
                    return Ok(());
                }
                let mut name = PWSTR::null();
                let target = if args
                    .cast::<ICoreWebView2NewWindowRequestedEventArgs2>()
                    .is_ok_and(|a| a.Name(&mut name).is_ok())
                {
                    take_pwstr(name)
                } else {
                    String::new()
                };
                if target == "__rove_chrome_store_install__" {
                    let mut user = BOOL::default();
                    args.IsUserInitiated(&mut user)?;
                    if user.as_bool()
                        && url::Url::parse(&url).ok().as_ref().and_then(chrome_store::detail_id).is_some()
                    {
                        // Bind the click to the actual requester's listing. The event loop also
                        // checks the live top-level URL before opening the confirmation page.
                        let frame = args.cast::<ICoreWebView2NewWindowRequestedEventArgs3>()?
                            .OriginalSourceFrameInfo()?;
                        let mut source = PWSTR::null();
                        frame.Source(&mut source)?;
                        if take_pwstr(source) == url {
                            let _ = p.send_event(Event::Command(Command::PrepareChromeStoreTab {
                                id: source_id.clone(),
                                expected_url: Some(url),
                            }));
                        }
                    }
                } else if let Some(point) = peek_target(&target) {
                    let mut user = BOOL::default();
                    args.IsUserInitiated(&mut user)?;
                    if user.as_bool() {
                        let _ = p.send_event(Event::PeekRequest(source_id.clone(), url, point));
                    }
                } else {
                    let mut user = BOOL::default();
                    args.IsUserInitiated(&mut user)?;
                    let Some(inbox) = popup_inbox.upgrade().filter(|_| user.as_bool()) else { return Ok(()); };
                    if inbox.borrow().len() < 4 {
                        let deferral = args.GetDeferral()?;
                        let mut queue = inbox.borrow_mut();
                        queue.push_back(WebPopupRequest {
                            source: source_id.clone(),
                            url: if blank { "about:blank".into() } else { url },
                            navigation: Rc::downgrade(&nav),
                            generation: nav.external_document.generation(),
                            args,
                            deferral,
                        });
                        if p.send_event(Event::WebPopupRequested).is_err() {
                            let rejected = queue.pop_back();
                            drop(queue);
                            drop(rejected);
                        }
                    }
                }
            }
        }
        Ok(())
    }));
    unsafe {
        view.webview().add_NewWindowRequested(&popup, &mut token)?;
    }
    let id2 = id.clone();
    let p = proxy.clone();
    let nav = navigation.clone();
    let source = SourceChangedEventHandler::create(Box::new(move |sender, args| {
        if let Some(sender) = sender {
            let mut new_document = BOOL(1);
            unsafe {
                if let Some(args) = args { let _ = args.IsNewDocument(&mut new_document); }
            }
            let url = page_source(&sender)?;
            *nav.current.borrow_mut() = url.clone();
            let _ = p.send_event(Event::Source(id2.clone(), hwnd, url, new_document.as_bool()));
        }
        Ok(())
    }));
    unsafe {
        view.webview().add_SourceChanged(&source, &mut token)?;
    }
    let p = proxy.clone();
    let source_id = id.clone();
    let nav = navigation.clone();
    let document_loaded = ContentLoadingEventHandler::create(Box::new(move |_, _| {
        nav.external_document.changed();
        Ok(())
    }));
    unsafe { view.webview().add_ContentLoading(&document_loaded, &mut token)?; }
    if let Ok(web) = view.webview().cast::<ICoreWebView2_18>() {
        let external = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
            // Eligible gestures were handled at navigation/new-window time. Suppress any
            // fallback OS/WebView confirmation, including unrequested redirected launches.
            if let Some(args) = args { unsafe { args.SetCancel(true)?; } }
            Ok(())
        }));
        unsafe { web.add_LaunchingExternalUriScheme(&external, &mut token)?; }
    }
    let local_navigation = Cell::new(None);
    let starting = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            unsafe {
                let host_navigation = navigation.host_navigation.replace(false);
                let mut value = PWSTR::null();
                args.Uri(&mut value)?;
                let url = take_pwstr(value);
                let mut kind = COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT;
                if let Ok(args) = args.cast::<ICoreWebView2NavigationStartingEventArgs3>() {
                    let _ = args.NavigationKind(&mut kind);
                }
                // A file may be opened by the address bar, by tab history, or
                // from another local page. Web pages cannot initiate file loads.
                if model::is_local_file(&url) {
                    let mut id = 0;
                    args.NavigationId(&mut id)?;
                    let mut redirected = BOOL::default();
                    args.IsRedirected(&mut redirected)?;
                    let allowed = if redirected.as_bool() {
                        // WebView2 adds a trailing slash to directory URLs.
                        local_navigation.get() == Some(id)
                    } else {
                        host_navigation || kind == COREWEBVIEW2_NAVIGATION_KIND_BACK_OR_FORWARD
                            || model::is_local_file(&navigation.current.borrow())
                    };
                    if allowed {
                        local_navigation.set(Some(id));
                    } else {
                        args.SetCancel(true)?;
                    }
                    return Ok(());
                }
                local_navigation.set(None);
                if host_navigation || kind != COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT {
                    return Ok(());
                }
                let mut user = BOOL::default();
                let mut redirected = BOOL::default();
                args.IsUserInitiated(&mut user)?;
                args.IsRedirected(&mut redirected)?;
                if !user.as_bool() || redirected.as_bool() {
                    return Ok(());
                }
                // Keep app links out of tab history and show the prompt outside the callback.
                if !model::is_web(&url) {
                    if let Some(uri) = crate::external_uri::request(&url, true) {
                        args.SetCancel(true)?;
                        let _ = p.send_event(Event::OpenApp(crate::external_uri::Request::new(
                            source_id.clone(), uri, &navigation.current.borrow(), &navigation.external_document,
                        )));
                    }
                } else if navigation.bookmarked.get()
                    && crate::bookmarks::leaves_site(&navigation.current.borrow(), &url)
                {
                    args.SetCancel(true)?;
                    let _ = p.send_event(Event::Open(source_id.clone(), url));
                }
            }
        }
        Ok(())
    }));
    unsafe {
        view.webview()
            .add_NavigationStarting(&starting, &mut token)?;
    }
    let zoom_id = id.clone();
    let zoom_hwnd = view.hwnd().0 as isize;
    let audio_id = id.clone();
    let zoom_proxy = proxy.clone();
    let audio_proxy = proxy.clone();
    if let Ok(core) = view.webview().cast::<ICoreWebView2_15>() {
        let icon = FaviconChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sender) = sender {
                let core = sender.cast::<ICoreWebView2_15>()?;
                let mut value = PWSTR::null();
                unsafe {
                    core.Source(&mut value)?;
                }
                let page_url = take_pwstr(value);
                let capture_proxy = proxy.clone();
                let capture_id = id.clone();
                let capture_url = page_url.clone();
                crate::favicon::capture(&core, move |icon| {
                    let _ = capture_proxy.send_event(Event::Favicon(capture_id, capture_url, icon));
                })?;
                // WebView2's favicon store only holds 16 and 32 pixel bitmaps; the
                // page's declared SVG or 64px+ icon is what stays sharp when cached.
                if let Ok(web) = core.cast::<ICoreWebView2>() {
                    let link_proxy = proxy.clone();
                    let link_id = id.clone();
                    let link_url = page_url;
                    let _ = crate::favicon::discover_links(&web, move |links| {
                        if !links.is_empty() {
                            let _ =
                                link_proxy.send_event(Event::FaviconLinks(link_id, link_url, links));
                        }
                    });
                }
            }
            Ok(())
        }));
        unsafe {
            core.add_FaviconChanged(&icon, &mut token)?;
        }
    }
    // WebView2 delivers Ctrl+wheel to its own controller, even inside an iframe.
    let zoom = ZoomFactorChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            if let Ok(factor) = crate::site::zoom_factor_controller(&sender) {
                let _ = zoom_proxy.send_event(Event::Zoom(zoom_id.clone(), zoom_hwnd, factor));
            }
        }
        Ok(())
    }));
    unsafe {
        view.controller().add_ZoomFactorChanged(&zoom, &mut token)?;
    }
    // Sound: drives the tab row's speaker indicator and the mute label.
    let audio = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            if let Ok(playing) = crate::site::is_playing_audio_core(&sender) {
                let _ = audio_proxy.send_event(Event::Audio(audio_id.clone(), hwnd, playing));
            }
        }
        Ok(())
    }));
    unsafe {
        view.webview()
            .cast::<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8>()?
            .add_IsDocumentPlayingAudioChanged(&audio, &mut token)?;
    }
    Ok(())
}
/// Reconciles one operation using its current state, both for notifications and
/// the watchdog. Receiving every byte does not imply COMPLETED: WebView2 may
/// still be checking or renaming the file.
fn sync_download(
    operation: &ICoreWebView2DownloadOperation,
    id: &str,
    downloads: &RefCell<Downloads>,
    ops: &RefCell<HashMap<String, ICoreWebView2DownloadOperation>>,
) -> windows::core::Result<bool> {
    let current = downloads.borrow().get(id).cloned();
    let Some(current) = current.filter(DownloadItem::is_active) else {
        return Ok(false);
    };
    unsafe {
        let mut code = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
        operation.State(&mut code)?;
        let mut received = current.received as i64;
        let _ = operation.BytesReceived(&mut received);
        let mut total = current.total as i64;
        let _ = operation.TotalBytesToReceive(&mut total);
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
        if code == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            operation.InterruptReason(&mut reason)?;
        }
        let path = if code == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
            let mut pointer = PWSTR::null();
            operation.ResultFilePath(&mut pointer).ok()
                .map(|_| take_pwstr(pointer))
        } else {
            None
        };
        let mut downloads = downloads.borrow_mut();
        // A COM getter above may have dispatched the terminal callback already.
        let Some(current) = downloads.get(id).filter(|item| item.is_active()).map(|item| item.state)
        else {
            return Ok(false);
        };
        downloads.set_progress(id, received.max(0) as u64, total.max(0) as u64);
        let next = if code == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
            if let Some(path) = path.filter(|path| !path.is_empty()) {
                if let Some(item) = downloads.get_mut(id) {
                    item.path = path;
                    if let Some(name) = FilePath::new(&item.path).file_name() {
                        item.filename = name.to_string_lossy().into_owned();
                    }
                }
            }
            downloads.finish(id, DownloadState::Finished, None);
            DownloadState::Finished
        } else if code == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
                downloads.finish(id, DownloadState::Cancelled, None);
                DownloadState::Cancelled
            } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
                if let Some(item) = downloads.get_mut(id) {
                    item.state = DownloadState::Paused;
                }
                DownloadState::Paused
            } else {
                let state = if crate::downloads::is_security_interrupt(reason) {
                    DownloadState::Blocked
                } else {
                    DownloadState::Failed
                };
                downloads.finish(
                    id, state,
                    Some(crate::downloads::interrupt_reason_text(reason)),
                );
                state
            }
        } else {
            if let Some(item) = downloads.get_mut(id) {
                item.state = DownloadState::InProgress;
            }
            DownloadState::InProgress
        };
        drop(downloads);
        if !next.is_active() {
            let removed = ops.borrow_mut().remove(id);
            drop(removed);
        }
        Ok(next != current)
    }
}

/// Attaches Zigzag's state machine to one WebView2 download: progress ticks are
/// coalesced for the UI, and the operation is forgotten once it can no longer
/// be paused or resumed.
fn track_download(
    operation: &ICoreWebView2DownloadOperation,
    id: String,
    downloads: Rc<RefCell<Downloads>>,
    ops: Rc<RefCell<HashMap<String, ICoreWebView2DownloadOperation>>>,
    proxy: EventLoopProxy<Event>,
) -> windows::core::Result<()> {
    let state_downloads = downloads.clone();
    let state_ops = ops.clone();
    let state_proxy = proxy.clone();
    let state_id = id.clone();
    let state = StateChangedEventHandler::create(Box::new(move |sender, _| {
        let Some(sender) = sender else { return Ok(()) };
        let persist = sync_download(&sender, &state_id, &state_downloads, &state_ops)?;
        let _ = state_proxy.send_event(Event::DownloadsChanged { persist });
        Ok(())
    }));
    let mut token = 0;
    unsafe { operation.add_StateChanged(&state, &mut token)?; }
    let bytes_downloads = downloads;
    let bytes_proxy = proxy;
    let bytes_id = id;
    let last_update = Rc::new(Cell::new(Instant::now() - Duration::from_secs(1)));
    let bytes = BytesReceivedChangedEventHandler::create(Box::new(move |sender, _| {
        unsafe {
        let Some(sender) = sender else { return Ok(()) };
        let mut received = 0i64;
        sender.BytesReceived(&mut received)?;
        let mut total = 0i64;
        let _ = sender.TotalBytesToReceive(&mut total);
        bytes_downloads
            .borrow_mut()
            .set_progress(&bytes_id, received.max(0) as u64, total.max(0) as u64);
        // WebView2 can tick many times a second; the panel only needs ~8 fps.
        let now = Instant::now();
        if now.duration_since(last_update.get()) >= Duration::from_millis(120) {
            last_update.set(now);
            let _ = bytes_proxy.send_event(Event::DownloadsChanged { persist: false });
        }
        Ok(())
        }
    }));
    unsafe { operation.add_BytesReceivedChanged(&bytes, &mut token)?; }
    Ok(())
}
// Window names are untrusted input. Only finite normalized click coordinates are accepted.
fn peek_target(name: &str) -> Option<Option<Point>> {
    if name == "__era_peek__" {
        return Some(None);
    }
    let value = name.strip_prefix("__era_peek__:")?;
    let point = value.split_once(',').and_then(|(x, y)| {
        let x = x.parse::<f64>().ok()?;
        let y = y.parse::<f64>().ok()?;
        ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some(Point { x, y })
    });
    Some(point)
}
#[cfg(test)]
#[path = "download_tests.rs"]
mod download_tests;
#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn normalized_link_metadata_is_bounded() {
        let p = peek_target("__era_peek__:0.25,0.75").unwrap().unwrap();
        assert_eq!(p.x, 0.25);
        assert_eq!(p.y, 0.75);
        for name in [
            "__era_peek__:NaN,0.5",
            "__era_peek__:1.1,0",
            "__era_peek__:-1,0",
            "__era_peek__:0,inf",
        ] {
            assert!(peek_target(name).unwrap().is_none())
        }
        assert!(peek_target("_blank").is_none());
    }
}

fn register_accelerators(
    view: &WebView, proxy: EventLoopProxy<Event>, find_open: Rc<Cell<bool>>,
    peek_visible: Rc<Cell<bool>>, downloads_open: Rc<Cell<bool>>,
    tab_switching: Rc<Cell<bool>>,
    settings: Rc<RefCell<crate::settings::Settings>>, page_fullscreen: Option<Rc<Cell<bool>>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let p = proxy.clone();
    let shortcut_settings = settings;
    let source = view.hwnd().0 as isize;
    let reader = page_fullscreen.is_none();
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            unsafe {
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let mut key = 0;
                args.VirtualKey(&mut key)?;
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                let alt = GetKeyState(VK_MENU.0 as i32) < 0;
                if tab_switching.get() && !alt {
                    let input = match key {
                        27 => Some(TabSwitcherInput::Cancel),
                        13 => Some(TabSwitcherInput::Commit { id: None }),
                        37 | 38 => Some(TabSwitcherInput::Step { reverse: true }),
                        39 | 40 => Some(TabSwitcherInput::Step { reverse: false }),
                        _ => None,
                    };
                    if let Some(input) = input {
                        args.SetHandled(true)?;
                        let _ = p.send_event(Event::Command(Command::TabSwitcher { input }));
                        return Ok(());
                    }
                }
                let action = if key == 27 && !ctrl && !alt && !shift {
                    // WebView2 handles Escape for its fullscreen element first.
                    if page_fullscreen.as_ref().is_some_and(|fullscreen| fullscreen.get()) { return Ok(()); }
                    // Esc closes the downloads panel first, then the find bar,
                    // then Peek.
                    if downloads_open.get() { Some("downloadsEscape".into()) }
                    else if find_open.get() { Some("findEscape".into()) }
                    else if peek_visible.get() { Some("escape".into()) }
                    else if reader { Some("readerEscape".into()) }
                    else {
                        let _ = p.send_event(Event::Shortcut("cancelMcp".into(), false, source));
                        None
                    }
                }
                    // Ctrl+J opens the downloads panel, like Chrome.
                    else if ctrl && !alt && !shift && key == 74 { Some("downloads".into()) }
                    else if reader && !ctrl && !alt && !shift && key == 116 { Some("reload".into()) }
                    // Browser-standard page zoom: Ctrl+plus/minus/0, also from
                    // the OEM keys, the numpad and Ctrl+Shift+plus.
                    else if ctrl && !alt && (key == 187 || key == 107) { Some("zoomIn".into()) }
                    else if ctrl && !alt && (key == 189 || key == 109) { Some("zoomOut".into()) }
                    else if ctrl && !alt && !shift && (key == 48 || key == 96) { Some("zoomReset".into()) }
                    else if ctrl && !alt && !shift && (49..=57).contains(&key) { Some(format!("space:{}", key - 49)) }
                    else {
                        let settings = shortcut_settings.borrow();
                        settings.action(&crate::settings::Shortcut {key, ctrl, alt, shift})
                            .filter(|action| action != "readAloud" || settings.read_aloud_enabled)
                            .or_else(|| match (ctrl, alt, shift, key) {
                                (true, false, true, 78) => Some("inPrivate".into()),
                                (true, false, false, 72) => Some("historyOpen".into()),
                                (true, false, false, 80) => Some("printPage".into()),
                                (true, false, false, 83) => Some("savePageAs".into()),
                                _ => None,
                            })
                    };
                if let Some(action) = action {
                    args.SetHandled(true)?;
                    if key == 9 && ctrl && !alt && matches!(action.as_str(), "cycle" | "cyclePrevious") {
                        let input = TabSwitcherInput::Step { reverse: action == "cyclePrevious" };
                        let _ = p.send_event(Event::Command(Command::TabSwitcher { input }));
                        return Ok(());
                    }
                    if matches!(action.as_str(), "historyOpen" | "printPage" | "savePageAs" | "readAloud" | crate::settings::COPY_SCREENSHOT_SHORTCUT | crate::settings::SWAP_SPLIT_SHORTCUT) {
                        let mut status = Default::default();
                        args.PhysicalKeyStatus(&mut status)?;
                        if status.WasKeyDown.as_bool() { return Ok(()); }
                    }
                    let _ = p.send_event(Event::Shortcut(action, false, source));
                }
            }
        }
        Ok(())
    }));
    let mut token = 0;
    unsafe {
        view.controller()
            .add_AcceleratorKeyPressed(&handler, &mut token)?;
    }
    Ok(())
}
