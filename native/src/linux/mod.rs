//! GTK owns the desktop window and WebKitGTK renders the shell and each web tab.
mod downloads;
mod pages;
mod updates;
#[cfg(test)]
mod smoke;

use crate::update_task::UpdateTask;
use crate::{
    external_uri, history, history_search,
    model::{self, Command, Rect, State},
    session_writer::SessionWriter,
    settings::{BrowsingDataKind, Shortcut, SWAP_SPLIT_SHORTCUT},
    state_snapshot::Publisher,
    storage::{Entry, Storage},
};
use futures_channel::mpsc::{unbounded, UnboundedSender};
use futures_util::StreamExt;
use gtk::{gdk, gio, glib, prelude::*};
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    fs::{DirBuilder, File, OpenOptions},
    io::Cursor,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

const UI_URL: &str = "era://ui/index.html";
static ASSETS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../dist");
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Sender = UnboundedSender<Event>;

enum Event {
    Command(Command),
    Page(pages::Event),
    OpenApp(external_uri::Request),
    DismissSidebarMenu,
    UpdateDownloading(UpdateTask, String),
    UpdateChecked(UpdateTask, std::result::Result<updates::Check, String>),
    Download(downloads::Event),
    HistorySearch(history_search::Request, rusqlite::Result<Vec<Entry>>),
    HistoryPage(String, rusqlite::Result<history::Page>),
    HistoryEdit(String, rusqlite::Result<(bool, bool)>),
    DataCleared(Option<String>, BrowsingDataKind, bool),
    Error(String),
}

struct App {
    window: gtk::Window,
    drag_regions: Vec<Rect>,
    ui: WebView,
    pages: pages::Pages,
    downloads: downloads::Downloads,
    state: State,
    writer: SessionWriter,
    search: history_search::Search,
    publisher: Publisher,
    sender: Sender,
    external_urls: Vec<String>,
    overlay: bool,
    quit_pending: bool,
    update_task: Option<UpdateTask>,
    update_download: Option<updates::Download>,
    restart: Option<updates::Restart>,
    swap_key_held: Cell<Option<u16>>,
    closing: Rc<Cell<bool>>,
    layout: Option<(Rect, Option<Rect>)>,
    external_app: Option<(external_uri::Request, gio::AppInfo)>,
    external_prompt: Value,
    external_shown_at: Instant,
    _ui_context: WebContext,
    _profile_lock: File,
}

pub fn run() -> Result<()> {
    let profile = std::env::var_os("ERA_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            directories::ProjectDirs::from("", "Era", "EraBrowser")
                .map(|project| project.data_local_dir().to_owned())
        })
        .ok_or("无法定位用户数据目录")?;
    gtk::init()?;
    let external_urls = std::env::args_os()
        .skip(1)
        .filter_map(|arg| arg.into_string().ok())
        .filter(|url| model::is_web(url))
        .collect();
    let app = App::new(&std::path::absolute(profile)?, external_urls)?;
    gtk::main();
    app.borrow().writer.flush()?;
    let restart = app.borrow_mut().restart.take();
    drop(app); // Release the profile lock before re-executing Rove.
    if let Some(restart) = restart {
        restart.start()?;
    }
    Ok(())
}

impl App {
    fn new(profile: &Path, external_urls: Vec<String>) -> Result<Rc<RefCell<Self>>> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(profile)?;
        let profile_lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(profile.join("webkit.lock"))?;
        profile_lock.try_lock()?;
        let storage = Storage::open(profile)?;
        let state = storage.load()?;
        let (sender, mut receiver) = unbounded();
        let writer = SessionWriter::new(profile, {
            let sender = sender.clone();
            move |error| send(&sender, Event::Error(error))
        })?;
        let search = history_search::Search::new(profile.to_owned(), {
            let sender = sender.clone();
            move |request, result| send(&sender, Event::HistorySearch(request, result))
        })?;
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("Rove");
        // A hidden custom titlebar keeps GTK's client-side resize borders and shadow.
        window.set_titlebar(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        if let Ok(icon) =
            gtk::gdk_pixbuf::Pixbuf::from_read(Cursor::new(include_bytes!("../../assets/icon.png")))
        {
            window.set_icon(Some(&icon));
        }
        window.set_default_size(1280, 820);
        window.set_size_request(480, 400);
        let layers = gtk::Overlay::new();
        let shell = gtk::Box::new(gtk::Orientation::Vertical, 0);
        layers.add(&shell);
        window.add(&layers);

        let mut ui_context = WebContext::new(Some(profile.join("webkit-ui")));
        let initialization = format!(
            "window.__ERA_NATIVE__=true;window.__ERA_PLATFORM__='linux';window.__ERA_INITIAL_STATE__={};",
            serde_json::to_string(&state)?
        );
        let ui = WebViewBuilder::new_with_web_context(&mut ui_context)
            .with_custom_protocol("era".into(), |_, req| asset(req.uri()))
            .with_url(UI_URL)
            .with_initialization_script(initialization)
            .with_navigation_handler(|url| url == UI_URL)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_ipc_handler({
                let sender = sender.clone();
                move |req| {
                    if req.uri() == UI_URL && req.body().len() <= 16_384 {
                        if let Ok(command) = serde_json::from_str(req.body()) {
                            send(&sender, Event::Command(command));
                        }
                    }
                }
            })
            .build_gtk(&shell)?;
        shell.show();
        layers.show();
        let downloads = downloads::Downloads::new(storage)?;
        let pages = pages::Pages::new(layers, profile, sender.clone(), &downloads)?;

        let mut app = Self {
            window: window.clone(),
            drag_regions: Vec::new(),
            ui,
            pages,
            downloads,
            state,
            writer,
            search,
            publisher: Publisher::default(),
            sender,
            external_urls,
            overlay: false,
            quit_pending: false,
            update_task: None,
            update_download: None,
            restart: None,
            swap_key_held: Cell::new(None),
            closing: Rc::default(),
            layout: None,
            external_app: None,
            external_prompt: Value::Null,
            external_shown_at: Instant::now(),
            _ui_context: ui_context,
            _profile_lock: profile_lock,
        };
        app.open_external_urls();
        let app = Rc::new(RefCell::new(app));
        Self::connect_titlebar(&app);
        if let Some(settings) = window.settings() {
            let weak = Rc::downgrade(&app);
            settings.connect_gtk_enable_animations_notify(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.borrow_mut().sync_pages();
                }
            });
        }
        let weak = Rc::downgrade(&app);
        glib::MainContext::default().spawn_local(async move {
            while let Some(event) = receiver.next().await {
                let Some(app) = weak.upgrade() else { break };
                let mut app = app.borrow_mut();
                if let Err(error) = app.handle(event) {
                    app.emit(json!({"type":"error","message":error.to_string()}));
                }
            }
        });
        window.connect_delete_event({
            let sender = app.borrow().sender.clone();
            let closing = app.borrow().closing.clone();
            move |_, _| {
                if closing.get() {
                    return glib::Propagation::Proceed;
                }
                send(
                    &sender,
                    Event::Command(Command::Window {
                        action: "close".into(),
                    }),
                );
                glib::Propagation::Stop
            }
        });
        window.connect_destroy(|_| {
            if gtk::main_level() > 0 {
                gtk::main_quit();
            }
        });
        let weak = Rc::downgrade(&app);
        window.connect_key_press_event(move |window, event| {
            weak.upgrade().map_or(glib::Propagation::Proceed, |app| {
                app.borrow().page_shortcut(window, event)
            })
        });
        let weak = Rc::downgrade(&app);
        window.connect_key_release_event(move |_, event| {
            if let Some(app) = weak.upgrade() {
                let app = app.borrow();
                if app.swap_key_held.get() == Some(event.hardware_keycode()) {
                    app.swap_key_held.set(None);
                }
            }
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(&app);
        window.connect_focus_out_event(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.borrow().swap_key_held.set(None);
            }
            glib::Propagation::Proceed
        });
        window.show();
        show_preview_notice(&window, &app.borrow().state.settings.language);
        Ok(app)
    }

    fn emit(&self, event: Value) {
        // The script is evaluated only in the isolated, bundled UI WebView.
        let script = format!("window.dispatchEvent(new MessageEvent('message',{{data:{event}}}));");
        if let Err(error) = self.ui.evaluate_script(&script) {
            eprintln!("Rove UI: {error}");
        }
    }

    fn publish(&mut self) {
        let message = self.publisher.message(&mut self.state);
        self.emit(message);
    }

    fn save(&self) {
        self.writer.save(self.state.clone());
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Command(command) => self.command(command)?,
            Event::DismissSidebarMenu => self.emit(json!({"type":"sidebarMenuDismissed"})),
            Event::UpdateDownloading(task, _) | Event::UpdateChecked(task, _) if task.cancelled() => {}
            Event::UpdateDownloading(_, version) => self.update_status(
                "downloading", "发现新版本，正在下载 Linux 更新…", Some(&version), None,
            ),
            Event::UpdateChecked(_, result) => {
                self.update_task = None;
                match result {
                    Ok(updates::Check::Current) => self.update_status(
                        "current", "Canary 已是最新版本。", None, None,
                    ),
                    Ok(updates::Check::Ready(download)) => {
                        self.update_status("ready", "更新已下载并校验，可以重启安装。",
                            Some(&download.version), Some(&download.id));
                        self.update_download = Some(download);
                    }
                    Err(message) => self.update_status("error", &message, None, None),
                }
            }
            Event::OpenApp(request) => {
                if request.live() && self.external_app.is_none() && self.external_pane(&request.tab).is_some() {
                    let scheme = request.url.scheme();
                    if let Some(app) = gio::AppInfo::default_for_uri_scheme(scheme) {
                        self.external_app = Some((request, app));
                        let _ = self.ui.focus();
                    } else {
                        self.emit(json!({"type":"error", "message":external_uri::no_handler(scheme, &self.state.settings.language)}));
                    }
                }
            }
            Event::Page(event) => match self.pages.handle(event, &mut self.state, &self.writer) {
                Some(pages::Update::State) => {
                    if self.pages.find_outdated(&self.state) { self.close_find(); }
                    self.save();
                    self.publish();
                }
                Some(pages::Update::Message(message)) => self.emit(message),
                None => {}
            },
            Event::Download(event) => {
                if let Some(items) = self.downloads.handle(event)? {
                    self.emit(json!({"type":"downloads","items":items}));
                }
            }
            Event::HistorySearch(request, result) => {
                let ticket = request.ticket();
                if self.search.complete(request) {
                    let entries = result?;
                    self.emit(match ticket {
                        Some(ticket) => json!({"type":"history","entries":entries,"ticket":ticket}),
                        None => json!({"type":"history","entries":entries}),
                    });
                }
            }
            Event::HistoryPage(ticket, result) => {
                self.emit(match result {
                    Ok(page) => json!({"type":"historyPage","requestId":ticket,"historyPage":page}),
                    Err(_) => json!({"type":"historyPage","requestId":ticket}),
                });
            }
            Event::HistoryEdit(ticket, result) => {
                self.emit(json!({"type":"historyEdit","requestId":ticket,"ok":result.is_ok()}));
                if let Ok((true, can_undo)) = result {
                    self.search.invalidate();
                    self.emit(json!({"type":"historyChanged","canUndo":can_undo}));
                }
            }
            Event::DataCleared(request_id, kind, ok) => {
                if ok && kind == BrowsingDataKind::History {
                    self.search.invalidate();
                    self.emit(json!({"type":"historyChanged","canUndo":false}));
                }
                self.emit(
                    json!({"type":"dataCleared","requestId":request_id,"action":kind,"ok":ok}),
                );
            }
            Event::Error(message) => self.emit(json!({"type":"error","message":message})),
        }
        self.sync_external_app();
        Ok(())
    }

    fn toggle_maximize(&self) {
        if self.window.is_maximized() {
            self.window.unmaximize();
        } else {
            self.window.maximize();
        }
    }

    fn connect_titlebar(app: &Rc<RefCell<Self>>) {
        let state = Rc::downgrade(app);
        app.borrow().window.connect_is_maximized_notify(move |window| {
            if let Some(app) = state.upgrade() {
                if let Ok(app) = app.try_borrow() {
                    app.emit(json!({"type":"windowState","maximized":window.is_maximized()}));
                }
            }
        });
        let ui = app.borrow().ui.webview();
        let weak = Rc::downgrade(app);
        let start = Cell::new(None);
        ui.connect_event(move |view, event| {
            use gdk::EventType::*;
            use glib::Propagation::{Proceed, Stop};
            match event.event_type() {
                ButtonPress | DoubleButtonPress if event.button() == Some(1) => {
                    start.set(None);
                    let (Some(app), Some((x, y))) = (weak.upgrade(), event.coords()) else {
                        return Proceed;
                    };
                    let Ok(app) = app.try_borrow() else {
                        return Proceed;
                    };
                    if app.overlay
                        || app.quit_pending
                        || !app.drag_regions.iter().any(|r| {
                            x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
                        })
                    {
                        return Proceed;
                    }
                    if event.event_type() == DoubleButtonPress {
                        app.toggle_maximize();
                    } else {
                        start.set(event.root_coords());
                    }
                    Stop
                }
                MotionNotify => {
                    let Some((sx, sy)) = start.get() else {
                        return Proceed;
                    };
                    // Wait for real movement so the compositor doesn't swallow double clicks.
                    if !event
                        .state()
                        .is_some_and(|s| s.contains(gdk::ModifierType::BUTTON1_MASK))
                    {
                        start.set(None);
                        return Proceed;
                    }
                    if let Some((x, y)) = event.root_coords() {
                        if view.drag_check_threshold(sx as i32, sy as i32, x as i32, y as i32) {
                            start.set(None);
                            if let Some(window) = view.toplevel().and_downcast::<gtk::Window>() {
                                window.begin_move_drag(1, x as i32, y as i32, event.time());
                            }
                        }
                    }
                    Stop
                }
                ButtonRelease if event.button() == Some(1) && start.take().is_some() => Stop,
                _ => Proceed,
            }
        });
    }

    fn command(&mut self, command: Command) -> Result<()> {
        if self.quit_pending
            && !matches!(
                command,
                Command::QuitResponse { .. } | Command::Overlay { .. }
            )
        {
            return Ok(());
        }
        if !self.state.onboarding.completed
            && !matches!(
                command,
                Command::Ready
                    | Command::Presented
                    | Command::Window { .. }
                    | Command::WindowChrome { .. }
                    | Command::QuitResponse { .. }
                    | Command::Overlay { .. }
                    | Command::Layout { .. }
                    | Command::OnboardingBack { .. }
                    | Command::OnboardingAdvance { .. }
                    | Command::UpdateSettings { .. }
                    | Command::Theme
                    | Command::UpdateSpace { .. }
            )
        {
            return Ok(());
        }
        match command {
            Command::Ready => {
                updates::clean_previous();
                self.publish();
                self.emit(json!({"type":"windowState","maximized":self.window.is_maximized()}));
                let items = self.downloads.items();
                self.emit(json!({"type":"downloads","items":items}));
                self.search.submit(String::new(), None);
                self.sync_pages();
            }
            Command::PermissionAnswer { id, allowed, .. } => {
                self.sync_external_app();
                if self.external_prompt["id"].as_str() == Some(id.as_str())
                    && (allowed != Some(true) || self.external_shown_at.elapsed() >= external_uri::CONFIRM_DELAY)
                {
                    if let Some((request, app)) = self.external_app.take() {
                        self.sync_external_app();
                        if allowed == Some(true) {
                            app.launch_uris(&[request.url.as_str()], None::<&gio::AppLaunchContext>)?;
                        }
                    }
                }
            }
            Command::Layout {
                primary,
                secondary,
                viewport,
                ..
            } if primary.valid_page()
                && secondary.is_none_or(|rect| rect.valid_page())
                && viewport.is_none_or(|viewport| viewport.valid()) =>
            {
                self.layout = Some((primary, secondary));
                self.place_pages();
            }
            Command::Overlay { visible, sidebar_menu, .. } => {
                self.pages.set_sidebar_menu(sidebar_menu && !visible);
                if self.overlay != visible {
                    self.overlay = visible;
                    self.place_pages();
                }
            }
            Command::WindowChrome { drag_regions, .. } => self.drag_regions = drag_regions,
            Command::Window { action } => match action.as_str() {
                "minimize" => self.window.iconify(),
                "maximize" => self.toggle_maximize(),
                "close" => self.request_quit()?,
                _ => {}
            },
            Command::QuitResponse { confirm, always } => {
                self.quit_pending = false;
                if confirm {
                    if always {
                        self.state.settings.ask_before_quit = false;
                        self.save();
                    }
                    self.quit()?;
                } else {
                    self.emit(json!({"type":"quitConfirmation","visible":false}));
                }
            }
            Command::Back { id } => {
                self.pages
                    .history(&self.state, id.as_deref(), pages::Navigation::Back)
            }
            Command::Forward { id } => {
                self.pages
                    .history(&self.state, id.as_deref(), pages::Navigation::Forward)
            }
            Command::Reload { id } => {
                self.pages
                    .history(&self.state, id.as_deref(), pages::Navigation::Reload)
            }
            Command::UpdateCancel => {
                if let Some(task) = self.update_task.take() { task.cancel(); }
                self.update_download = None;
                self.update_status("idle", "", None, None);
            }
            Command::UpdateCheck => {
                if self.update_task.is_some() {
                    return Ok(());
                }
                if let Some(download) = &self.update_download {
                    self.update_status("ready", "更新已下载并校验，可以重启安装。",
                        Some(&download.version), Some(&download.id));
                    return Ok(());
                }
                let task = UpdateTask::default();
                self.update_task = Some(task.clone());
                self.update_status("checking", "正在检查更新…", None, None);
                let sender = self.sender.clone();
                std::thread::spawn(move || {
                    let result = updates::check(&task, |version| {
                        send(&sender, Event::UpdateDownloading(task.clone(), version.to_owned()));
                    });
                    send(&sender, Event::UpdateChecked(task, result));
                });
            }
            Command::UpdateInstall { offer_id } => {
                if self.update_task.is_some() {
                    return Ok(());
                }
                if let Some(download) = self.update_download.as_ref().filter(|d| d.id == offer_id) {
                    self.update_status("installing", "正在准备安装更新。", Some(&download.version), None);
                    let installed = self.writer.flush().map_err(|e| e.to_string())
                        .and_then(|_| download.install());
                    match installed {
                        Ok(restart) => {
                            self.restart = Some(restart);
                            self.closing.set(true);
                            self.window.close();
                        }
                        Err(message) => {
                            self.update_download = None;
                            self.update_status("error", &message, None, None);
                        }
                    }
                }
            }
            Command::FindOpen => {
                if self.pages.find_open() {
                    let _ = self.ui.focus();
                    self.emit(json!({"type":"findFocus"}));
                } else if let Some(can_find_both) = self.pages.start_find(&self.state) {
                    let _ = self.ui.focus();
                    self.emit(json!({"type":"findOpen","canFindBoth":can_find_both}));
                }
            }
            Command::FindClose => self.close_find(),
            Command::FindStart { query, both } => self.pages.find(&self.state, &query, both),
            Command::FindNext { backwards, pane } => {
                if let Some(message) = self.pages.find_next(backwards, pane) {
                    self.emit(message);
                }
            }
            Command::Zoom { action } => {
                if let Some(factor) = self.pages.zoom(&mut self.state, &action) {
                    self.save();
                    self.publish();
                    self.emit(json!({"type":"zoomNotice","factor":factor}));
                    self.emit(json!({"type":"zoom","factor":factor}));
                }
            }
            Command::Mute { id, muted } => {
                let id = id.unwrap_or_else(|| self.state.active_tab.clone());
                if let Some(tab) = self
                    .state
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.id == id || tab.bookmark_id.as_deref() == Some(&id))
                {
                    tab.muted = muted.unwrap_or(!tab.muted);
                    self.pages.set_muted(tab);
                    self.save();
                    self.publish();
                }
            }
            Command::History { query, ticket } => self.search.submit(query, ticket),
            Command::HistoryPage { ticket, query } => {
                let sender = self.sender.clone();
                self.writer.history_page(query, move |page| {
                    send(&sender, Event::HistoryPage(ticket, page))
                });
            }
            Command::HistoryEdit { ticket, change } => {
                let sender = self.sender.clone();
                self.writer.edit_history(change, move |result| {
                    send(&sender, Event::HistoryEdit(ticket, result))
                });
            }
            Command::ClearBrowsingData {
                kind,
                kinds,
                request_id,
            } => {
                for kind in kind
                    .into_iter()
                    .chain(kinds)
                    .collect::<std::collections::HashSet<_>>()
                {
                    let sender = self.sender.clone();
                    let request_id = request_id.clone();
                    let done = move |ok| send(&sender, Event::DataCleared(request_id, kind, ok));
                    match kind {
                        BrowsingDataKind::History => self.writer.clear_history(done),
                        BrowsingDataKind::Downloads => {
                            let result = self.downloads.clear();
                            done(result.is_ok());
                            self.emit(json!({"type":"downloads","items":result?}));
                        }
                        BrowsingDataKind::Cache | BrowsingDataKind::SiteData => {
                            self.pages.clear_data(kind, done)
                        }
                    }
                }
            }
            Command::DownloadAction { id, action } => {
                if let Some(items) = self.downloads.action(id.as_deref(), &action)? {
                    self.emit(json!({"type":"downloads","items":items}));
                }
            }
            Command::CopyText { text, request_id } => {
                gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&text);
                if let Some(request_id) = request_id {
                    self.emit(json!({"type":"copyResult","requestId":request_id,"ok":true}));
                }
            }
            Command::TabSwitcher { input } => {
                if let model::TabSwitcherInput::Step { reverse } = input {
                    self.cycle(reverse)?;
                }
            }
            command if library_command(&command) => {
                let active = self.state.active_tab.clone();
                let active_url = self.state.active().map(|tab| tab.url.clone());
                let split_partner = self.state.active().and_then(|tab| tab.split_with.clone());
                if let Command::SplitRatio { id, other, ratio } = &command {
                    self.state.set_split_ratio(id, other, *ratio);
                } else if let Command::ClearStep = command {
                    let targets = self
                        .state
                        .clear_targets(&self.pages.playing(), model::now_secs());
                    self.state.close_many(targets.ids.iter().map(String::as_str));
                } else {
                    self.state.apply(&command)?;
                }
                if self.state.active_tab != active
                    || self.state.active().map(|t| &t.url) != active_url.as_ref()
                    || self.state.active().and_then(|tab| tab.split_with.as_ref()) != split_partner.as_ref()
                    || self.pages.find_outdated(&self.state)
                {
                    self.close_find();
                }
                self.open_external_urls();
                self.save();
                self.publish();
                self.sync_pages();
                if matches!(command, Command::OpenHistory) {
                    self.emit(json!({"type":"historyRefresh"}));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn open_external_urls(&mut self) {
        if !self.state.onboarding.completed || self.external_urls.is_empty() {
            return;
        }
        for url in self.external_urls.drain(..) {
            if let Err(error) = self.state.new_tab(&url) {
                eprintln!("Rove: {error}");
            }
        }
        self.save();
    }

    fn cycle(&mut self, backwards: bool) -> Result<()> {
        let ids = self.state.navigable_ids();
        let Some(index) = ids.iter().position(|id| id == &self.state.active_tab) else {
            return Ok(());
        };
        let step = if backwards { ids.len() - 1 } else { 1 };
        self.command(Command::Activate {
            id: ids[(index + step) % ids.len()].clone(),
        })
    }

    fn sync_pages(&mut self) {
        if let Some(gtk) = self.window.settings() {
            let dark = self.state.theme == "dark";
            if gtk.is_gtk_application_prefer_dark_theme() != dark {
                gtk.set_gtk_application_prefer_dark_theme(dark);
            }
        }
        self.downloads.apply(&self.state.settings);
        let reduce_motion = self.state.settings.reduce_motion
            || self.window.settings().is_some_and(|gtk| !gtk.is_gtk_enable_animations());
        pages::set_smooth_scrolling(&self.ui.webview(), !reduce_motion);
        self.pages.sync(&self.state, reduce_motion);
        self.place_pages();
        let factor = self.pages.zoom_factor(&self.state);
        self.emit(json!({"type":"zoom","factor":factor}));
    }

    fn update_status(&self, phase: &str, message: &str, version: Option<&str>, offer_id: Option<&str>) {
        self.emit(json!({"type":"updateStatus","phase":phase,"message":message,
            "channel":"canary","source":"gitlab","version":version,"offerId":offer_id}));
    }

    fn external_pane(&self, tab: &str) -> Option<Rect> {
        if self.overlay || self.quit_pending || !self.state.onboarding.completed
            || !self.state.visible_tab(tab)
        { return None; }
        let (left, right) = self.layout?;
        let rect = if self.state.active_tab == tab { left } else { right? };
        (rect.valid() && rect.width > 0. && rect.height > 0.).then_some(rect)
    }

    fn sync_external_app(&mut self) {
        let next = self.external_app.as_ref().and_then(|(request, app)| {
            let rect = self.external_pane(&request.tab)?;
            request.live().then(|| request.prompt(rect, Some(&app.display_name())))
        });
        if next.is_none() { self.external_app = None; }
        let next = next.unwrap_or(Value::Null);
        if next != self.external_prompt {
            let changed = next["id"] != self.external_prompt["id"];
            self.external_prompt = next;
            if changed {
                self.external_shown_at = Instant::now();
                self.place_pages();
            }
            self.emit(json!({"type":"permissionState", "permissionPrompt":self.external_prompt, "permissionTabs":[]}));
        }
    }

    fn place_pages(&self) {
        // In GTK the page widgets sit above the shell, just like other shell modals.
        self.pages.place(&self.state, self.layout.filter(|_| !self.overlay && self.external_app.is_none()));
    }

    fn close_find(&mut self) {
        if self.pages.close_find() {
            self.emit(json!({"type":"findClosed"}));
        }
    }

    fn request_quit(&mut self) -> Result<()> {
        if self.state.onboarding.completed && self.state.settings.ask_before_quit {
            self.quit_pending = true;
            let _ = self.ui.focus();
            self.emit(json!({"type":"quitConfirmation","visible":true}));
        } else {
            self.quit()?;
        }
        Ok(())
    }

    fn quit(&self) -> Result<()> {
        self.writer.flush()?;
        self.closing.set(true);
        self.window.close();
        Ok(())
    }

    fn page_shortcut(&self, window: &gtk::Window, event: &gdk::EventKey) -> glib::Propagation {
        if !self.pages.has_focus(window) || self.quit_pending {
            return glib::Propagation::Proceed;
        }
        let Some(action) = shortcut(&self.state, event) else {
            return glib::Propagation::Proceed;
        };
        match action.as_str() {
            "address" | "new" | "desk" | "settings" | "historyOpen" | "downloads" => {
                let _ = self.ui.focus();
                self.emit(json!({"type":"shortcut","action":action}));
            }
            "zoomIn" | "zoomOut" | "zoomReset" => {
                let action = match action.as_str() {
                    "zoomIn" => "in",
                    "zoomOut" => "out",
                    _ => "reset",
                };
                send(
                    &self.sender,
                    Event::Command(Command::Zoom {
                        action: action.into(),
                    }),
                );
            }
            "find" => send(&self.sender, Event::Command(Command::FindOpen)),
            SWAP_SPLIT_SHORTCUT => {
                if !self.overlay && self.swap_key_held.replace(Some(event.hardware_keycode())) != Some(event.hardware_keycode()) {
                    if let Some((id, other)) = self.state.active().and_then(|tab| {
                        tab.split_with.as_ref().map(|other| (tab.id.clone(), other.clone()))
                    }) {
                        send(&self.sender, Event::Command(Command::SwapSplit { id, other }));
                    }
                }
            }
            "cycle" | "cyclePrevious" => send(
                &self.sender,
                Event::Command(Command::TabSwitcher {
                    input: model::TabSwitcherInput::Step {
                        reverse: action == "cyclePrevious",
                    },
                }),
            ),
            action => {
                if let Ok(command) = serde_json::from_value(json!({"type":action})) {
                    send(&self.sender, Event::Command(command));
                } else {
                    return glib::Propagation::Proceed;
                }
            }
        }
        glib::Propagation::Stop
    }
}

fn show_preview_notice(window: &gtk::Window, language: &str) {
    let (title, description, dismiss) = match language {
        "en" => (
            "Rove for Linux is in preview",
            "This version may be unstable. Some features are still in development.",
            "Got it",
        ),
        "zh-TW" => (
            "Rove Linux 版仍處於預覽階段",
            "此版本可能不穩定，部分功能仍在開發中。",
            "我知道了",
        ),
        _ => (
            "Rove Linux 版仍处于预览阶段",
            "此版本可能不稳定，部分功能仍在开发中。",
            "我知道了",
        ),
    };
    let dialog = gtk::MessageDialog::builder()
        .title("Rove")
        .transient_for(window)
        .destroy_with_parent(true)
        .window_position(gtk::WindowPosition::CenterOnParent)
        .modal(true)
        .message_type(gtk::MessageType::Warning)
        .text(title)
        .secondary_text(description)
        .build();
    dialog.add_button(dismiss, gtk::ResponseType::Ok);
    dialog.set_default_response(gtk::ResponseType::Ok);
    dialog.connect_response(|dialog, response| {
        if response == gtk::ResponseType::Ok {
            dialog.close();
        }
    });
    dialog.show();
}

fn library_command(command: &Command) -> bool {
    matches!(
        command,
        Command::New { .. }
            | Command::Navigate { .. }
            | Command::OpenAfter { .. }
            | Command::Activate { .. }
            | Command::Close { .. }
            | Command::CloseOthers { .. }
            | Command::CloseBelow { .. }
            | Command::Duplicate { .. }
            | Command::Restore { .. }
            | Command::RenameTab { .. }
            | Command::Reorder { .. }
            | Command::PlaceTab { .. }
            | Command::Move { .. }
            | Command::Pin { .. }
            | Command::OpenBookmark { .. }
            | Command::UnloadBookmark { .. }
            | Command::ResetBookmark { .. }
            | Command::SeparateBookmark { .. }
            | Command::UpdateBookmark { .. }
            | Command::PinBookmark { .. }
            | Command::UnpinBookmark { .. }
            | Command::FavoriteTab { .. }
            | Command::SaveFavorite { .. }
            | Command::RemoveFavorite { .. }
            | Command::MoveFavorite { .. }
            | Command::CreatePinFolder { .. }
            | Command::RenamePinFolder { .. }
            | Command::CollapsePinFolder { .. }
            | Command::RemovePinFolder { .. }
            | Command::PlacePin { .. }
            | Command::SwitchSpace { .. }
            | Command::CreateSpace { .. }
            | Command::UpdateSpace { .. }
            | Command::DeleteSpace { .. }
            | Command::ReorderSpace { .. }
            | Command::Sidebar
            | Command::SidebarFocus
            | Command::SidebarWidth { .. }
            | Command::Theme
            | Command::Borderless
            | Command::ClearStep
            | Command::Split { .. }
            | Command::Unsplit { .. }
            | Command::SplitRatio { .. }
            | Command::SwapSplit { .. }
            | Command::OpenHistory
            | Command::OpenSettings { .. }
            | Command::SettingsPane { .. }
            | Command::UpdateSettings { .. }
            | Command::UpdateNewTab { .. }
            | Command::OnboardingOpen
            | Command::OnboardingAdvance { .. }
            | Command::OnboardingBack { .. }
    )
}

fn shortcut(state: &State, event: &gdk::EventKey) -> Option<String> {
    use gdk::{keys::constants as key, ModifierType as Mod};
    let mods = event.state();
    if mods.intersects(Mod::SUPER_MASK | Mod::META_MASK) {
        return None;
    }
    let (ctrl, alt, shift) = (
        mods.contains(Mod::CONTROL_MASK),
        mods.contains(Mod::MOD1_MASK),
        mods.contains(Mod::SHIFT_MASK),
    );
    let keyval = event.keyval();
    if ctrl && !alt {
        match keyval {
            key::equal | key::plus | key::KP_Add => return Some("zoomIn".into()),
            key::minus | key::KP_Subtract => return Some("zoomOut".into()),
            key::_0 | key::KP_0 => return Some("zoomReset".into()),
            key::j if !shift => return Some("downloads".into()),
            key::h if !shift => return Some("historyOpen".into()),
            _ => {}
        }
    }
    if keyval == key::F5 && !ctrl && !alt && !shift {
        return Some("reload".into());
    }
    let key = match keyval {
        key::Tab | key::ISO_Left_Tab => 9,
        key::Page_Up => 33,
        key::Page_Down => 34,
        key::End => 35,
        key::Home => 36,
        key::Left => 37,
        key::Up => 38,
        key::Right => 39,
        key::Down => 40,
        key::semicolon | key::colon => 186,
        key::equal | key::plus => 187,
        key::comma | key::less => 188,
        key::minus | key::underscore => 189,
        key::period | key::greater => 190,
        key::slash | key::question => 191,
        key::grave | key::asciitilde => 192,
        key::bracketleft | key::braceleft => 219,
        key::backslash | key::bar => 220,
        key::bracketright | key::braceright => 221,
        key::apostrophe | key::quotedbl => 222,
        value if (key::F1..=key::F12).contains(&value) => *value - *key::F1 + 112,
        _ => keyval.to_unicode()?.to_ascii_uppercase() as u32,
    };
    state.settings.action(&Shortcut {
        key,
        ctrl,
        alt,
        shift,
    })
}

fn send(sender: &Sender, event: Event) {
    let _ = sender.unbounded_send(event);
}

fn asset(uri: &wry::http::Uri) -> wry::http::Response<Cow<'static, [u8]>> {
    let path = uri.path().trim_start_matches('/');
    let file = (uri.host() == Some("ui"))
        .then(|| ASSETS.get_file(path))
        .flatten();
    let mime = match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    };
    wry::http::Response::builder()
        .status(if file.is_some() { 200 } else { 404 })
        .header("Content-Type", mime)
        .header("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https: data:; connect-src https://github-contributions-api.jogruber.de; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'")
        .body(Cow::Borrowed(file.map(|f| f.contents()).unwrap_or(b"Not found")))
        .expect("static asset headers are valid")
}
