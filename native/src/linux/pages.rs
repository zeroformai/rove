use super::{downloads, send, Result, Sender};
use crate::{
    model::{self, Command, FindPane, Rect, State, Tab},
    session_writer::SessionWriter,
    settings::BrowsingDataKind,
};
use gtk::{gio, glib, prelude::*};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::Path,
    rc::Rc,
};
use webkit2gtk::{
    ContextMenuAction, ContextMenuExt, ContextMenuItem, ContextMenuItemExt, HitTestResultExt,
    CookieManagerExt, CookiePersistentStorage, FindControllerExt, FindOptions, LoadEvent,
    NavigationPolicyDecision, NavigationPolicyDecisionExt, PermissionRequestExt, PolicyDecisionExt,
    PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt, SettingsExt,
    URIRequestExt, UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
    WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManager,
    WebsiteDataManagerExtManual, WebsiteDataTypes,
};

pub enum Event {
    Changed(String, u64, Change),
    Matches(String, u64, String, u32),
    Audio(String, u64, bool),
}

pub enum Change {
    Started,
    Committed,
    Finished,
    Location,
    Title,
}

pub enum Navigation {
    Back,
    Forward,
    Reload,
}

pub enum Update {
    State,
    Message(Value),
}

pub(super) fn set_smooth_scrolling(view: &WebView, enabled: bool) {
    if let Some(settings) = WebViewExt::settings(view) {
        if settings.enables_smooth_scrolling() != enabled {
            settings.set_enable_smooth_scrolling(enabled);
        }
    }
}

struct Page {
    view: WebView,
    container: gtk::Box,
    instance: u64,
    url: String,
    reduce_motion: bool,
}

impl Page {
    fn sync_page_motion(&self) {
        let script = crate::page_motion::configure(self.view.can_go_back(), self.reduce_motion);
        self.view.evaluate_javascript(&script, Some("roveSwipe"), None, None::<&gio::Cancellable>, |_| {});
    }

    fn place(&self, rect: Option<Rect>) {
        if let Some(rect) = rect.filter(|r| r.width >= 1. && r.height >= 1.) {
            let x = rect.x.max(0.).round() as i32;
            let y = rect.y.max(0.).round() as i32;
            let width = ((rect.x + rect.width).round() as i32 - x).max(1);
            let height = ((rect.y + rect.height).round() as i32 - y).max(1);
            self.container.set_margin_start(x);
            self.container.set_margin_top(y);
            self.container.set_size_request(width, height);
            self.container.show();
        } else {
            self.container.hide();
        }
    }
}

struct Find {
    id: String,
    pane: Option<FindPane>,
    url: String,
    query: String,
    total: u32,
    active: u32,
}

pub struct Pages {
    layers: gtk::Overlay,
    context: WebContext,
    data: WebsiteDataManager,
    sender: Sender,
    pages: HashMap<String, Page>,
    instance: u64,
    find: Vec<Find>,
    find_target: Option<(String, String)>,
    sidebar_menu: Rc<Cell<bool>>,
    link_labels: Rc<Cell<(&'static str, &'static str)>>,
}

impl Pages {
    pub fn new(
        layers: gtk::Overlay,
        profile: &Path,
        sender: Sender,
        downloads: &downloads::Downloads,
    ) -> Result<Self> {
        let profile = profile.join("webkit-pages");
        std::fs::create_dir_all(&profile)?;
        let profile = profile
            .to_str()
            .ok_or("WebKitGTK 资料目录需要 UTF-8 路径")?;
        let data = WebsiteDataManager::builder()
            .base_data_directory(profile)
            .base_cache_directory(format!("{profile}/cache"))
            .build();
        let context = WebContext::builder().website_data_manager(&data).build();
        if let Some(cookies) = context.cookie_manager() {
            cookies.set_persistent_storage(
                &format!("{profile}/cookies.sqlite"),
                CookiePersistentStorage::Sqlite,
            );
        }
        downloads.connect(&context, sender.clone());
        Ok(Self {
            layers,
            context,
            data,
            sender,
            pages: HashMap::new(),
            instance: 0,
            find: Vec::new(),
            find_target: None,
            sidebar_menu: Rc::default(),
            link_labels: Rc::default(),
        })
    }

    pub fn set_sidebar_menu(&self, open: bool) {
        self.sidebar_menu.set(open);
    }

    pub fn sync(&mut self, state: &State, reduce_motion: bool) {
        self.link_labels.set(match state.settings.language.as_str() {
            "en" => ("Go to this page", "Open link in new tab"),
            "zh-TW" => ("前往這個頁面", "在新分頁中開啟這個連結"),
            _ => ("转到这个页面", "在新的页面中打开这个链接"),
        });
        let tabs: HashMap<_, _> = state
            .tabs
            .iter()
            .filter(|tab| model::is_web(&tab.url))
            .map(|tab| (tab.id.as_str(), tab))
            .collect();
        self.pages.retain(|id, page| {
            if !tabs.contains_key(id.as_str()) {
                self.layers.remove(&page.container);
                return false;
            }
            true
        });
        if !state.onboarding.completed {
            return;
        }
        for id in visible_ids(state).into_iter().flatten() {
            if let Some(tab) = tabs.get(id) {
                if !self.pages.contains_key(id) {
                    let page = self.build(tab, reduce_motion);
                    self.pages.insert(tab.id.clone(), page);
                }
            }
        }
        for (id, page) in &mut self.pages {
            let tab = tabs[id.as_str()];
            if page.reduce_motion != reduce_motion {
                page.reduce_motion = reduce_motion;
                set_smooth_scrolling(&page.view, !reduce_motion);
                page.sync_page_motion();
            }
            if page.url != tab.url {
                page.url.clone_from(&tab.url);
                page.view.load_uri(&page.url);
            }
            page.view.set_is_muted(tab.muted);
            page.view.set_zoom_level(zoom_for(state, tab));
        }
    }

    pub fn place(&self, state: &State, layout: Option<(Rect, Option<Rect>)>) {
        let [primary, secondary] = visible_ids(state);
        for (id, page) in &self.pages {
            let rect = layout.and_then(|(left, right)| {
                if primary == Some(id) {
                    Some(left)
                } else if secondary == Some(id) {
                    right
                } else {
                    None
                }
            });
            page.place(rect);
        }
    }

    fn build(&mut self, tab: &Tab, reduce_motion: bool) -> Page {
        self.instance += 1;
        let instance = self.instance;
        let view = WebView::builder().web_context(&self.context).build();
        set_smooth_scrolling(&view, !reduce_motion);
        if let Some(manager) = view.user_content_manager() {
            manager.add_script(&UserScript::for_world(
                crate::page_motion::SCRIPT, UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start, "roveSwipe", &[], &[],
            ));
        }
        let selection = menu_selection(&view);
        view.connect_context_menu({
            let labels = self.link_labels.clone();
            let sender = self.sender.clone();
            let id = tab.id.clone();
            move |_, menu, _, target| {
                let selected = selection.take();
                let url = match target.link_uri() {
                    Some(uri) => crate::import::web_url(&uri),
                    None if target.context_is_selection() && !target.context_is_editable() => selected,
                    None => None,
                };
                let Some(url) = url else { return false };
                for item in menu.items() {
                    if matches!(item.stock_action(), ContextMenuAction::OpenLink | ContextMenuAction::OpenLinkInNewWindow) {
                        menu.remove(&item);
                    }
                }
                let (go, open) = labels.get();
                for (name, label, new_tab) in [("open-link-in-new-tab", open, true), ("go-to-link", go, false)] {
                    let action = gio::SimpleAction::new(name, None);
                    let sender = sender.clone();
                    let id = id.clone();
                    let url = url.clone();
                    action.connect_activate(move |_, _| {
                        let command = if new_tab {
                            Command::New { url: url.clone() }
                        } else {
                            Command::Navigate { id: Some(id.clone()), url: url.clone() }
                        };
                        send(&sender, super::Event::Command(command));
                    });
                    menu.prepend(&ContextMenuItem::from_gaction(&action, label, None));
                }
                false
            }
        });
        let external_document = Rc::new(crate::external_uri::Document::default());
        view.connect_button_press_event({
            let sidebar_menu = self.sidebar_menu.clone();
            let sender = self.sender.clone();
            move |_, _| {
                // A page is above the shell's scrim. Dismiss the menu here
                // and don't forward this press to the website.
                if sidebar_menu.replace(false) {
                    send(&sender, super::Event::DismissSidebarMenu);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        });
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_javascript_can_open_windows_automatically(false);
            settings.set_enable_back_forward_navigation_gestures(true);
        }
        let sender = self.sender.clone();
        let id = tab.id.clone();
        let document = external_document.clone();
        view.connect_decide_policy(move |view, decision, kind| {
            if kind == PolicyDecisionType::NavigationAction {
                let allowed = decision
                    .downcast_ref::<NavigationPolicyDecision>()
                    .and_then(|decision| decision.navigation_action())
                    .is_some_and(|mut action| {
                        let Some(url) = action.request().and_then(|request| request.uri()) else {
                            return false;
                        };
                        if allowed_navigation(&url) {
                            return true;
                        }
                        let gesture = action.is_user_gesture() && !action.is_redirect();
                        if let Some(uri) = crate::external_uri::request(&url, gesture) {
                            let source = view.uri().unwrap_or_default();
                            send(&sender, super::Event::OpenApp(crate::external_uri::Request::new(
                                id.clone(), uri, &source, &document,
                            )));
                        }
                        false
                    });
                if !allowed {
                    decision.ignore();
                    return true;
                }
            }
            if kind == PolicyDecisionType::Response
                && decision
                    .downcast_ref::<ResponsePolicyDecision>()
                    .is_some_and(|response| {
                        response.is_main_frame_main_resource() && !response.is_mime_type_supported()
                    })
            {
                decision.download();
                return true;
            }
            false
        });
        view.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        view.connect_create({
            let sender = self.sender.clone();
            let id = tab.id.clone();
            let document = external_document.clone();
            move |view, action| {
                if action.is_user_gesture() {
                    if let Some(url) = action
                        .request()
                        .and_then(|req| req.uri())
                    {
                        if !model::is_web(&url) {
                            if let Some(uri) = crate::external_uri::request(&url, true) {
                                let source = view.uri().unwrap_or_default();
                                send(&sender, super::Event::OpenApp(crate::external_uri::Request::new(
                                    id.clone(), uri, &source, &document,
                                )));
                            }
                            return None;
                        }
                        send(
                            &sender,
                            super::Event::Command(Command::OpenAfter {
                                id: id.clone(),
                                url: url.into(),
                            }),
                        );
                    }
                }
                None
            }
        });
        let changed = {
            let id = tab.id.clone();
            let sender = self.sender.clone();
            move |change| {
                send(
                    &sender,
                    super::Event::Page(Event::Changed(id.clone(), instance, change)),
                )
            }
        };
        view.connect_load_changed({
            let changed = changed.clone();
            move |_, event| match event {
                LoadEvent::Started => {
                    external_document.changed();
                    changed(Change::Started);
                }
                LoadEvent::Committed => changed(Change::Committed),
                LoadEvent::Finished => changed(Change::Finished),
                _ => {}
            }
        });
        view.connect_uri_notify({
            let changed = changed.clone();
            move |view| {
                if !view.is_loading() {
                    changed(Change::Location)
                }
            }
        });
        view.connect_title_notify(move |_| changed(Change::Title));
        view.connect_is_playing_audio_notify({
            let sender = self.sender.clone();
            let id = tab.id.clone();
            move |view| {
                send(
                    &sender,
                    super::Event::Page(Event::Audio(id.clone(), instance, view.is_playing_audio())),
                )
            }
        });
        if let Some(controller) = view.find_controller() {
            let found = {
                let sender = self.sender.clone();
                let id = tab.id.clone();
                move |controller: &webkit2gtk::FindController, count| {
                    if let Some(query) = controller.search_text() {
                        send(
                            &sender,
                            super::Event::Page(Event::Matches(
                                id.clone(),
                                instance,
                                query.into(),
                                count,
                            )),
                        );
                    }
                }
            };
            controller.connect_counted_matches(found.clone());
            controller.connect_failed_to_find_text(move |controller| found(controller, 0));
        }

        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.set_halign(gtk::Align::Start);
        container.set_valign(gtk::Align::Start);
        container.set_direction(gtk::TextDirection::Ltr);
        container.pack_start(&view, true, true, 0);
        self.layers.add_overlay(&container);
        view.show();
        view.load_uri(&tab.url);
        Page {
            view,
            container,
            instance,
            url: tab.url.clone(),
            reduce_motion,
        }
    }

    pub fn handle(
        &mut self,
        event: Event,
        state: &mut State,
        writer: &SessionWriter,
    ) -> Option<Update> {
        match event {
            Event::Changed(id, instance, change) => {
                let page = self
                    .pages
                    .get_mut(&id)
                    .filter(|page| page.instance == instance)?;
                let tab = state.tabs.iter_mut().find(|tab| tab.id == id)?;
                if matches!(change, Change::Finished | Change::Location) {
                    page.sync_page_motion();
                }
                let mut changed = false;
                if matches!(change, Change::Started | Change::Finished) {
                    let loading = page.view.is_loading();
                    changed = tab.loading != loading;
                    tab.loading = loading;
                }
                let uri = page.view.uri().filter(|uri| model::is_web(uri));
                let title = page.view.title().filter(|title| !title.trim().is_empty());
                if let Some(uri) = uri {
                    let url_changed = uri.as_str() != tab.url;
                    if matches!(change, Change::Committed | Change::Location) {
                        if url_changed {
                            if !model::same_origin(&tab.url, &uri) {
                                tab.favicon = None;
                            }
                            tab.url = uri.to_string();
                            page.url.clone_from(&tab.url);
                            changed = true;
                        }
                        if state.settings.remember_history
                            && (url_changed || matches!(change, Change::Committed))
                        {
                            writer.visit(title.as_deref().unwrap_or(""), &uri);
                        }
                    }
                    if uri.as_str() == tab.url && !matches!(change, Change::Started) {
                        if let Some(title) = title.filter(|title| title.as_str() != tab.title) {
                            tab.title = title.chars().take(512).collect();
                            changed = true;
                            if state.settings.remember_history {
                                writer.update_history_title(&tab.title, &tab.url);
                            }
                        }
                    }
                }
                page.view
                    .set_zoom_level(zoom_for(state, state.tabs.iter().find(|tab| tab.id == id)?));
                changed.then_some(Update::State)
            }
            Event::Matches(id, instance, query, count) => {
                self.pages
                    .get(&id)
                    .filter(|page| page.instance == instance)?;
                let find = self
                    .find
                    .iter_mut()
                    .find(|find| find.id == id && find.query == query)?;
                find.total = count.min(10_000);
                find.active = if find.total == 0 { 0 } else { find.active.clamp(1, find.total) };
                Some(Update::Message(match_message(find)))
            }
            Event::Audio(id, instance, playing) => {
                self.pages
                    .get(&id)
                    .filter(|page| page.instance == instance)?;
                Some(Update::Message(
                    json!({"type":"audio","id":id,"playing":playing}),
                ))
            }
        }
    }

    pub fn has_focus(&self, window: &gtk::Window) -> bool {
        window.focused_widget().is_some_and(|focus| {
            self.pages
                .values()
                .any(|page| focus.is_ancestor(&page.container))
        })
    }

    #[cfg(test)]
    pub(super) fn view(&self, id: &str) -> Option<WebView> {
        self.pages.get(id).map(|page| page.view.clone())
    }

    pub fn playing(&self) -> HashSet<String> {
        self.pages
            .iter()
            .filter(|(_, page)| page.view.is_playing_audio())
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn history(&self, state: &State, id: Option<&str>, action: Navigation) {
        let id = id.unwrap_or(&state.active_tab);
        if let Some(page) = self.pages.get(id).filter(|_| state.visible_tab(id)) {
            match action {
                Navigation::Back if page.view.can_go_back() => page.view.go_back(),
                Navigation::Forward if page.view.can_go_forward() => page.view.go_forward(),
                Navigation::Reload => page.view.reload(),
                _ => {}
            }
        }
    }

    pub fn zoom_factor(&self, state: &State) -> f64 {
        state
            .active()
            .map_or(state.settings.default_page_zoom, |tab| zoom_for(state, tab))
    }

    pub fn set_muted(&self, tab: &Tab) {
        if let Some(page) = self.pages.get(&tab.id) {
            page.view.set_is_muted(tab.muted);
        }
    }

    pub fn zoom(&self, state: &mut State, action: &str) -> Option<f64> {
        let tab = state.active()?;
        let page = self.pages.get(&tab.id)?;
        let site = model::site_key(&tab.url)?;
        let id = tab.id.clone();
        let per_tab = tab.zoom.is_some();
        let current = page.view.zoom_level();
        let default = state.settings.default_page_zoom;
        let factor = match action {
            "reset" => default,
            "in" => model::next_zoom(current, 1),
            "out" => model::next_zoom(current, -1),
            _ => return None,
        };
        if per_tab {
            state.tabs.iter_mut().find(|tab| tab.id == id)?.zoom = Some(factor);
        } else if factor == default {
            state.site_zoom.remove(&site);
        } else {
            state.site_zoom.insert(site.clone(), factor);
        }
        for tab in state
            .tabs
            .iter()
            .filter(|tab| model::site_key(&tab.url).as_ref() == Some(&site))
        {
            if let Some(page) = self.pages.get(&tab.id) {
                page.view.set_zoom_level(zoom_for(state, tab));
            }
        }
        Some(factor)
    }

    pub fn clear_data(&self, kind: BrowsingDataKind, done: impl FnOnce(bool) + Send + 'static) {
        let cache = WebsiteDataTypes::MEMORY_CACHE | WebsiteDataTypes::DISK_CACHE;
        let types = if kind == BrowsingDataKind::Cache {
            cache
        } else {
            WebsiteDataTypes::ALL - cache
        };
        self.data.clear(
            types,
            glib::TimeSpan::from_microseconds(0),
            None::<&gio::Cancellable>,
            move |result| done(result.is_ok()),
        );
    }

    pub fn find_open(&self) -> bool {
        self.find_target.is_some()
    }

    fn split_find_ids(&self, state: &State) -> Option<[String; 2]> {
        let [left, right] = state.split_find_tabs()?;
        self.pages.get(&left.id)?.view.find_controller()?;
        self.pages.get(&right.id)?.view.find_controller()?;
        Some([left.id.clone(), right.id.clone()])
    }

    pub fn start_find(&mut self, state: &State) -> Option<bool> {
        let id = state.active().and_then(|tab| tab.split_with.as_ref())
            .filter(|id| self.pages.get(*id).is_some_and(|page| page.view.has_focus()))
            .unwrap_or(&state.active_tab);
        let page = self.pages.get(id)?;
        page.view.find_controller()?;
        self.find_target = Some((id.clone(), page.url.clone()));
        Some(self.split_find_ids(state).is_some())
    }

    fn stop_find_sessions(&mut self) {
        for find in self.find.drain(..) {
            if let Some(controller) = self.pages.get(&find.id).and_then(|page| page.view.find_controller()) {
                controller.search_finish();
            }
        }
    }

    pub fn close_find(&mut self) -> bool {
        self.stop_find_sessions();
        self.find_target.take().is_some()
    }

    pub fn find_outdated(&self, state: &State) -> bool {
        self.find_target.as_ref().is_some_and(|(id, url)| {
            !state.visible_tab(id) || self.pages.get(id).is_none_or(|page| page.url != *url)
                || self.find.iter().any(|find| !state.visible_tab(&find.id)
                    || self.pages.get(&find.id).is_none_or(|page| page.url != find.url))
        })
    }

    pub fn find(&mut self, state: &State, query: &str, both: bool) {
        let Some((id, _)) = self.find_target.clone() else { return; };
        self.stop_find_sessions();
        let query = query.trim().chars().take(256).collect::<String>();
        if query.is_empty() { return; }
        let targets = if both {
            let Some([left, right]) = self.split_find_ids(state) else { return; };
            vec![(Some(FindPane::Left), left), (Some(FindPane::Right), right)]
        } else {
            vec![(None, id)]
        };
        for (pane, id) in targets {
            let Some(page) = self.pages.get(&id) else { continue; };
            let Some(controller) = page.view.find_controller() else { continue; };
            self.find.push(Find { id, pane, url: page.url.clone(), query: query.clone(), total: 0, active: 0 });
            let options = (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits();
            controller.count_matches(&query, options, 10_000);
            controller.search(&query, options, 10_000);
        }
    }

    pub fn find_next(&mut self, backwards: bool, pane: Option<FindPane>) -> Option<Value> {
        let find = self.find.iter_mut().find(|find| find.pane == pane && find.total > 0)?;
        let controller = self.pages.get(&find.id)?.view.find_controller()?;
        if backwards {
            controller.search_previous();
            find.active = if find.active <= 1 { find.total } else { find.active - 1 };
        } else {
            controller.search_next();
            find.active = find.active % find.total + 1;
        }
        Some(match_message(find))
    }
}

fn match_message(find: &Find) -> Value {
    json!({"type":"findMatches","findPane":find.pane,"count":find.total,"active":find.active})
}

fn visible_ids(state: &State) -> [Option<&str>; 2] {
    state
        .active()
        .filter(|_| state.onboarding.completed)
        .map_or([None, None], |tab| {
            [Some(tab.id.as_str()), tab.split_with.as_deref()]
        })
}

fn zoom_for(state: &State, tab: &Tab) -> f64 {
    tab.zoom
        .or_else(|| model::site_key(&tab.url).and_then(|site| state.site_zoom.get(&site).copied()))
        .unwrap_or(state.settings.default_page_zoom)
}

// WebKitGTK's hit test reports whether text is selected, but omits the text.
// Capture it in an isolated world immediately before the native context menu.
fn menu_selection(view: &WebView) -> Rc<Cell<Option<String>>> {
    let selected = Rc::new(Cell::new(None));
    let Some(manager) = view.user_content_manager() else { return selected };
    let slot = selected.clone();
    manager.connect_script_message_received(Some("menuSelection"), move |_, message| {
        slot.set(message.js_value().and_then(|value| model::selected_web_url(&value.to_string())));
    });
    if manager.register_script_message_handler_in_world("menuSelection", "roveMenu") {
        manager.add_script(&UserScript::for_world(
            r#"addEventListener("contextmenu", event => {
                if (!event.isTrusted) return;
                const text = event.target.isContentEditable ? "" : String(getSelection() || "").trim();
                window.webkit.messageHandlers.menuSelection.postMessage(text.length <= 8192 ? text : "");
            }, true)"#,
            UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, "roveMenu", &[], &[],
        ));
    }
    selected
}

fn allowed_navigation(url: &str) -> bool {
    model::is_web(url)
        || matches!(url, "about:blank" | "about:srcdoc")
        || url.starts_with("blob:")
        || url.starts_with("data:")
}
