use crate::model::{Command, Point};
use serde::Serialize;
use std::{cell::RefCell, rc::Rc};
use webview2_com::{
    take_pwstr, ContextMenuRequestedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ContextMenuItemCollection, ICoreWebView2ContextMenuRequestedEventArgs,
        ICoreWebView2ContextMenuTarget, ICoreWebView2Deferral, ICoreWebView2_11, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_CHECK_BOX, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_RADIO,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU,
    },
};
use windows::{
    core::{Interface, BOOL, PWSTR},
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::MapWindowPoints,
    },
};
use wry::{WebView, WebViewExtWindows};

pub const READ_ALOUD_SELECTION: i32 = i32::MIN;
const COPY_SCREENSHOT: i32 = i32::MIN + 1;
const SAVE_SCREENSHOT: i32 = i32::MIN + 2;
const GO_TO_LINK: i32 = i32::MIN + 3;
const OPEN_LINK_IN_NEW_TAB: i32 = i32::MIN + 4;

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Item {
    Separator,
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<Item>,
    },
    Command {
        id: i32,
        label: String,
        enabled: bool,
        shortcut: String,
        checked: Option<bool>,
        radio: bool,
    },
}

impl Item {
    fn command(id: i32, label: &str) -> Self {
        Self::Command {
            id, label: label.into(), enabled: true, shortcut: String::new(), checked: None, radio: false,
        }
    }

    fn allows(&self, id: i32) -> bool {
        match self {
            Self::Command {
                id: command,
                enabled,
                ..
            } => *enabled && *command == id,
            Self::Submenu { enabled, items, .. } => {
                *enabled && items.iter().any(|item| item.allows(id))
            }
            Self::Separator => false,
        }
    }
}

fn read_items(items: ICoreWebView2ContextMenuItemCollection) -> windows::core::Result<Vec<Item>> {
    unsafe {
        let mut count = 0;
        items.Count(&mut count)?;
        (0..count)
            .map(|index| {
                let item = items.GetValueAtIndex(index)?;
                let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
                item.Kind(&mut kind)?;
                if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                    return Ok(Item::Separator);
                }
                let mut label = PWSTR::null();
                item.Label(&mut label)?;
                let label = take_pwstr(label);
                let mut enabled = BOOL(0);
                item.IsEnabled(&mut enabled)?;
                let enabled = enabled.as_bool();
                if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU {
                    return Ok(Item::Submenu {
                        label,
                        enabled,
                        items: read_items(item.Children()?)?,
                    });
                }
                let radio = kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_RADIO;
                let checked = if radio || kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_CHECK_BOX {
                    let mut checked = BOOL(0);
                    item.IsChecked(&mut checked)?;
                    Some(checked.as_bool())
                } else {
                    None
                };
                let mut id = -1;
                item.CommandId(&mut id)?;
                let mut shortcut = PWSTR::null();
                item.ShortcutKeyDescription(&mut shortcut)?;
                Ok(Item::Command {
                    id,
                    label,
                    enabled,
                    shortcut: take_pwstr(shortcut),
                    checked,
                    radio,
                })
            })
            .collect()
    }
}

pub struct Request {
    pub source: HWND,
    location: POINT,
    pub items: Vec<Item>,
    selection: Option<String>,
    link: Option<String>,
    args: ICoreWebView2ContextMenuRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

impl Request {
    pub fn allow_link_actions(&mut self) {
        if self.link.is_none() { return; }
        self.items.splice(0..0, [
            Item::command(GO_TO_LINK, "转到这个页面"),
            Item::command(OPEN_LINK_IN_NEW_TAB, "在新的页面中打开这个链接"),
            Item::Separator,
        ]);
    }

    pub fn take_link_command(&mut self, command: i32, id: Option<&str>) -> Option<Command> {
        if !matches!(command, GO_TO_LINK | OPEN_LINK_IN_NEW_TAB)
            || !self.items.iter().any(|item| item.allows(command))
        {
            return None;
        }
        let url = self.link.take()?;
        Some(if command == GO_TO_LINK {
            Command::Navigate { id: id.map(str::to_owned), url }
        } else {
            Command::New { url }
        })
    }

    pub fn allow_screenshots(&mut self) {
        self.items.push(Item::Separator);
        self.items.extend([
            Item::command(COPY_SCREENSHOT, "复制网页截图"),
            Item::command(SAVE_SCREENSHOT, "保存网页截图…"),
        ]);
    }

    pub fn screenshot_action(&self, command: i32) -> Option<bool> {
        if !matches!(command, COPY_SCREENSHOT | SAVE_SCREENSHOT) {
            return None;
        }
        self.items.iter().any(|item| item.allows(command)).then_some(command == COPY_SCREENSHOT)
    }

    pub fn allow_read_aloud(&mut self) {
        if self.selection.is_none() { return; }
        self.items.insert(0, Item::Separator);
        self.items.insert(0, Item::command(READ_ALOUD_SELECTION, "朗读所选文本"));
    }

    pub fn take_read_aloud_selection(&mut self) -> Option<String> {
        if self.items.iter().any(|item| item.allows(READ_ALOUD_SELECTION)) {
            self.selection.take()
        } else {
            None
        }
    }

    pub fn anchor(&self, popup: HWND, scale: f64) -> Point {
        let mut origin = POINT::default();
        unsafe {
            MapWindowPoints(
                Some(self.source),
                Some(popup),
                std::slice::from_mut(&mut origin),
            );
        }
        // The request supplies WebView-local DIPs. Only the mapped HWND origin is in physical pixels.
        Point {
            x: f64::from(origin.x) / scale + f64::from(self.location.x),
            y: f64::from(origin.y) / scale + f64::from(self.location.y),
        }
    }

    pub fn select(&self, id: i32) {
        if id >= 0 && self.items.iter().any(|item| item.allows(id)) {
            let _ = unsafe { self.args.SetSelectedCommandId(id) };
        }
    }

    pub fn use_default(&self) {
        let _ = unsafe { self.args.SetHandled(false) };
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        let _ = unsafe { self.deferral.Complete() };
    }
}

pub type Inbox = Rc<RefCell<Option<Request>>>;

fn link_uri(target: &ICoreWebView2ContextMenuTarget) -> windows::core::Result<Option<String>> {
    unsafe {
        let mut linked = BOOL::default();
        target.HasLinkUri(&mut linked)?;
        if !linked.as_bool() { return Ok(None); }
        let mut uri = PWSTR::null();
        target.LinkUri(&mut uri)?;
        Ok(Some(take_pwstr(uri)))
    }
}

fn selected_text(target: &ICoreWebView2ContextMenuTarget) -> windows::core::Result<Option<String>> {
    unsafe {
        let mut editable = BOOL::default();
        let mut selected = BOOL::default();
        target.IsEditable(&mut editable)?;
        target.HasSelection(&mut selected)?;
        if editable.as_bool() || !selected.as_bool() { return Ok(None); }
        let mut text = PWSTR::null();
        target.SelectionText(&mut text)?;
        Ok(Some(take_pwstr(text)))
    }
}

pub fn register(
    view: &WebView,
    inbox: Inbox,
    read_aloud_enabled: impl Fn() -> bool + 'static,
    wake: impl Fn() -> bool + 'static,
) -> windows::core::Result<()> {
    let source = view.hwnd();
    let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        unsafe {
            let items = read_items(args.MenuItems()?)?;
            if items.is_empty() {
                return Ok(());
            }
            let mut location = POINT::default();
            args.Location(&mut location)?;
            let target = args.ContextMenuTarget().ok();
            let uri = target.as_ref().and_then(|t| link_uri(t).ok().flatten());
            let read_aloud = read_aloud_enabled();
            let text = target.as_ref().filter(|_| read_aloud || uri.is_none())
                .and_then(|t| selected_text(t).ok().flatten());
            // A link's visible text can point somewhere other than its actual destination.
            let link = match uri {
                Some(uri) => crate::import::web_url(&uri),
                None => text.as_deref().and_then(crate::model::selected_web_url),
            };
            let selection = text.as_deref().map(str::trim).filter(|s| read_aloud && !s.is_empty())
                .map(|s| s.chars().take(crate::read_aloud::TEXT_LIMIT).collect());
            let deferral = args.GetDeferral()?;
            let request = Request {
                source,
                location,
                items,
                selection,
                link,
                args,
                deferral,
            };
            request.args.SetHandled(true)?;
            let previous = inbox.replace(Some(request));
            drop(previous);
            if !wake() {
                if let Some(request) = inbox.take() {
                    request.use_default();
                }
            }
        }
        Ok(())
    }));
    unsafe {
        view.webview()
            .cast::<ICoreWebView2_11>()?
            .add_ContextMenuRequested(&handler, &mut 0)
    }
}
