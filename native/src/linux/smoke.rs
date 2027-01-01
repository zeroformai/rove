use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use webkit2gtk::{SettingsExt, WebView as GtkWebView, WebViewExt};
use wry::WebViewExtUnix;

#[test]
#[ignore = "requires a GTK display and an npm run build bundle"]
fn webkit_desktop_smoke() {
    gtk::init().unwrap();
    let fixture = Fixture::start();
    let profile = std::env::temp_dir().join(format!("rove-linux-{}", model::new_id()));
    let storage = Storage::open(&profile).unwrap();
    let mut state = storage.load().unwrap();
    state.settings.ask_before_quit = false;
    state.settings.download_folder = profile.to_string_lossy().into_owned();
    storage.save(&state).unwrap();

    let app = App::new(&profile, vec![fixture.url("first")]).unwrap();
    dismiss_preview_notice(&app);
    let ui = app.borrow().ui.webview();
    until("Vue shell loaded through bundled protocol", || {
        js(&ui, "document.documentElement.dataset.platform === 'linux'") == Some(json!(true))
    });
    assert!(!app.borrow().window.titlebar().unwrap().is_visible());
    until("onboarding has draggable titlebar space", || {
        !app.borrow().drag_regions.is_empty()
    });
    assert_eq!(
        js(&ui, "[...document.querySelectorAll('.window-controls button svg')].filter(icon => getComputedStyle(icon).visibility === 'visible' && icon.getBoundingClientRect().width > 0).length"),
        Some(json!(3))
    );
    for step in ["hello", "bring", "spaces", "tabs", "search", "sites", "ready"] {
        command(
            &ui,
            json!({"type":"onboardingAdvance","step":step,"skip":true,"sites":[]}),
        );
    }
    until("first web tab rendered", || {
        let app = app.borrow();
        app.state
            .active()
            .is_some_and(|tab| tab.title == "first" && !tab.loading)
            && app
                .pages
                .view(&app.state.active_tab)
                .is_some_and(|view| view.is_mapped())
    });
    let id = app.borrow().state.active_tab.clone();
    let first = app.borrow().pages.view(&id).unwrap();
    let animations = app.borrow().window.settings().unwrap().is_gtk_enable_animations();
    for reduce in [false, true, false] {
        {
            let mut app = app.borrow_mut();
            app.state.settings.reduce_motion = reduce;
            app.sync_pages();
        }
        for view in [&ui, &first] {
            assert_eq!(WebViewExt::settings(view).unwrap().enables_smooth_scrolling(), animations && !reduce);
        }
        until("viewport scrolling follows motion preferences", || {
            js(&first, "getComputedStyle(document.documentElement).scrollBehavior")
                == Some(json!(if animations && !reduce { "smooth" } else { "auto" }))
        });
    }
    assert_eq!(
        js(
            &first,
            "[typeof window.ipc, typeof window.__ERA_INITIAL_STATE__, typeof window.webkit?.messageHandlers?.ipc]"
        ),
        Some(json!(["undefined", "undefined", "undefined"]))
    );
    assert_eq!(
        js(&first, "document.querySelector('main').textContent"),
        Some(json!("rove rove"))
    );

    js(&first, "document.querySelector('#next').click(), true");
    until("link navigation updates sidebar title", || {
        js(
            &ui,
            "document.querySelector('.sidebar').textContent.includes('second')",
        ) == Some(json!(true))
    });
    command(&ui, json!({"type":"back"}));
    until("back uses WebKit navigation history", || {
        first.title().as_deref() == Some("first")
    });
    command(&ui, json!({"type":"forward"}));
    until("forward uses WebKit navigation history", || {
        first.title().as_deref() == Some("second")
    });

    command(&ui, json!({"type":"findOpen"}));
    until("find input opens", || {
        js(&ui, "Boolean(document.querySelector('.find-bar input'))") == Some(json!(true))
    });
    js(&ui, "document.querySelector('.find-bar input').value = 'rove', document.querySelector('.find-bar input').dispatchEvent(new Event('input')), true");
    until("native find count reaches the Vue shell", || {
        js(
            &ui,
            "document.querySelector('.find-count')?.textContent.includes('2') ?? false",
        ) == Some(json!(true))
    });
    command(&ui, json!({"type":"findClose"}));

    // Match the reported case: one real page and one bundled New Tab.
    command(&ui, json!({"type":"new"}));
    until("the new tab becomes active", || {
        app.borrow().state.active_tab != id
            && js(&ui, "Boolean(document.querySelector('.new-tab-page'))") == Some(json!(true))
    });
    let new_tab = app.borrow().state.active_tab.clone();
    command(&ui, json!({"type":"activate","id":id}));
    command(&ui, json!({"type":"split","id":id,"other":new_tab}));
    until("one webpage and one bundled New Tab are split", || {
        first.is_mapped()
            && js(&ui, "document.querySelectorAll('.sidebar .tab-row-split.selected .tab-label').length === 2 && Boolean(document.querySelector('.new-tab-page'))") == Some(json!(true))
    });
    // The row has a Close button after its labels; select the second label
    // explicitly rather than using :last-child.
    assert_eq!(
        js(&ui, r#"document.querySelectorAll('.sidebar .tab-row-split.selected .tab-label')[1].dispatchEvent(
          new MouseEvent('contextmenu', {bubbles:true, cancelable:true, clientX:160, clientY:260})), true"#),
        Some(json!(true))
    );
    until("the mixed split stays visible during the New Tab context menu", || {
        js(&ui, "Boolean(document.querySelector('.new-tab-page') && document.querySelector('.menu-scrim .context-menu'))") == Some(json!(true))
            && first.is_mapped() && !app.borrow().overlay
    });
    js(&ui, "document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})), true");
    command(&ui, json!({"type":"close","id":new_tab}));

    command(&ui, json!({"type":"new","url":fixture.url("third")}));
    until("second tab loads independently", || {
        app.borrow()
            .state
            .active()
            .is_some_and(|tab| tab.title == "third")
    });
    let other_id = app.borrow().state.active_tab.clone();
    let other = app.borrow().pages.view(&other_id).unwrap();
    assert!(!first.is_mapped());
    assert_eq!(
        js(&other, "localStorage.setItem('rove-test', 'kept'), true"),
        Some(json!(true))
    );
    command(&ui, json!({"type":"split","id":other_id,"other":id}));
    until("split maps both web views side by side", || {
        first.is_mapped()
            && other.is_mapped()
            && js(&first, "innerWidth")
                .and_then(|width| width.as_u64())
                .is_some_and(|width| (200..650).contains(&width))
            && js(&other, "innerWidth")
                .and_then(|width| width.as_u64())
                .is_some_and(|width| (200..650).contains(&width))
    });

    command(&ui, json!({"type":"findOpen"}));
    until("split find starts in single-page mode", || {
        js(&ui, "document.querySelector('.find-scope')?.getAttribute('aria-pressed')") == Some(json!("false"))
    });
    js(&ui, "document.querySelector('.find-bar input').value = 'rove', document.querySelector('.find-bar input').dispatchEvent(new Event('input')), true");
    until("single-page find reports its native count", || {
        js(&ui, "document.querySelector('.find-count')?.textContent.includes('3') ?? false") == Some(json!(true))
    });
    js(&ui, "document.querySelector('.find-scope').click(), true");
    until("dual find reports different native counts side by side", || {
        js(&ui, "[...document.querySelectorAll('.find-panes button')].map(b => b.textContent.trim())")
            == Some(json!(["左 1 / 3", "右 1 / 2"]))
    });
    js(&ui, "document.querySelectorAll('.find-panes button')[1].click(), true");
    js(&ui, "document.querySelectorAll('.find-button')[1].click(), true");
    until("stepping right does not move the left match", || {
        js(&ui, "[...document.querySelectorAll('.find-panes button')].map(b => b.textContent.trim())")
            == Some(json!(["左 1 / 3", "右 2 / 2"]))
    });
    command(&ui, json!({"type":"findClose"}));
    until("find bar closes before opening the sidebar menu", || {
        js(&ui, "!document.querySelector('.find-bar')") == Some(json!(true))
    });

    // A sidebar tab menu shares the shell WebView with New Tab. Opening it
    // must not unmap either native WebKitGTK pane behind the shell.
    let sidebar_menu = r#"document.querySelector('.sidebar [role=tab]').dispatchEvent(
      new MouseEvent('contextmenu', {bubbles:true, cancelable:true, clientX:160, clientY:260})), true"#;
    js(&ui, sidebar_menu);
    until("right-click opens the sidebar tab menu", || {
        js(&ui, "Boolean(document.querySelector('.menu-scrim .context-menu'))") == Some(json!(true))
    });
    until("the sidebar menu leaves both real webpages mapped", || {
        first.is_mapped() && other.is_mapped()
            && js(&ui, "document.querySelector('.menu-scrim .context-menu').getBoundingClientRect().right <= document.querySelector('.sidebar-track').getBoundingClientRect().right") == Some(json!(true))
    });
    js(&ui, "document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})), true");
    until("Escape dismisses the sidebar menu and preserves split", || {
        first.is_mapped() && other.is_mapped()
            && js(&ui, "!document.querySelector('.menu-scrim .context-menu')") == Some(json!(true))
    });

    js(
        &ui,
        "document.querySelector('.address-field').click(), true",
    );
    until("shell overlay hides native page surfaces", || {
        !first.is_mapped() && !other.is_mapped()
    });
    js(&ui, "document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})), true");
    until("dismissing overlay restores split", || {
        first.is_mapped() && other.is_mapped()
    });

    js(&other, "document.querySelector('#download').click(), true");
    until("WebKit download writes the fixture payload", || {
        std::fs::read(profile.join("fixture.txt")).is_ok_and(|bytes| bytes == b"rove download")
            && storage.load_downloads().is_ok_and(|items| {
                items
                    .iter()
                    .any(|item| item.state == crate::downloads::DownloadState::Finished)
            })
    });

    command(&ui, json!({"type":"settingsOpen","pane":"about"}));
    until(
        "bundled settings chunk loads through the custom protocol",
        || {
            js(&ui, "document.querySelector('.about-brand')?.textContent.includes('Linux / WebKitGTK') ?? false")
            == Some(json!(true))
        },
    );
    command(&ui, json!({"type":"activate","id":other_id}));

    js(&ui, "document.querySelector('.window-close').click(), true");
    until("trusted UI can close the window", || {
        !app.borrow().window.is_visible()
    });
    let saved = storage.load().unwrap();
    assert!(saved.onboarding.completed);
    assert_eq!(saved.active_tab, other_id);
    assert_eq!(
        saved.active().unwrap().split_with.as_deref(),
        Some(id.as_str())
    );
    assert!(storage
        .search("second")
        .is_ok_and(|entries| !entries.is_empty()));
    drop((ui, first, other, app));
    let restored = App::new(&profile, vec![]).unwrap();
    dismiss_preview_notice(&restored);
    until(
        "a new host restores both views and persistent site data",
        || {
            let app = restored.borrow();
            let Some(other) = app.pages.view(&other_id) else {
                return false;
            };
            if app.state.active_tab != other_id
                || !other.is_mapped()
                || !app.pages.view(&id).is_some_and(|view| view.is_mapped())
                || other.is_loading()
            {
                return false;
            }
            drop(app);
            js(&other, "localStorage.getItem('rove-test')") == Some(json!("kept"))
        },
    );
    restored.borrow().quit().unwrap();
    until("restored window closes", || {
        !restored.borrow().window.is_visible()
    });
    drop(restored);
    drop(storage);
    std::fs::remove_dir_all(profile).unwrap();
}

fn dismiss_preview_notice(app: &Rc<RefCell<App>>) {
    let window = app.borrow().window.clone();
    let notice = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::MessageDialog>().ok())
        .find(|dialog| dialog.transient_for().as_ref() == Some(&window))
        .expect("each Linux launch displays the preview notice");
    assert!(notice.is_mapped());
    assert!(notice.is_modal());
    assert_eq!(
        notice.secondary_text().as_deref(),
        Some("此版本可能不稳定，部分功能仍在开发中。")
    );
    notice
        .widget_for_response(gtk::ResponseType::Ok)
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .clicked();
    until(
        "dismissing the Linux preview notice closes the dialog",
        || !notice.is_visible(),
    );
}

fn command(ui: &GtkWebView, command: Value) {
    let body = serde_json::to_string(&command.to_string()).unwrap();
    assert_eq!(
        js(ui, &format!("window.ipc.postMessage({body}), true")),
        Some(json!(true))
    );
}

fn js(view: &GtkWebView, script: &str) -> Option<Value> {
    let result = Rc::new(RefCell::new(None));
    let reply = result.clone();
    view.evaluate_javascript(
        &format!("JSON.stringify(({script}))"),
        None,
        None,
        None::<&gtk::gio::Cancellable>,
        move |value| {
            *reply.borrow_mut() = Some(
                value
                    .ok()
                    .and_then(|value| serde_json::from_str(&value.to_string()).ok()),
            );
        },
    );
    until(&format!("JavaScript callback: {script}"), || result.borrow().is_some());
    let value = result.borrow_mut().take().flatten();
    value
}

fn until(description: &str, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    let context = glib::MainContext::default();
    loop {
        while context.pending() {
            context.iteration(false);
        }
        if predicate() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {description}");
        thread::sleep(Duration::from_millis(15));
    }
}

struct Fixture {
    listener: String,
    done: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let done = Arc::new(AtomicBool::new(false));
        let stopping = done.clone();
        let worker = thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                if stopping.load(Ordering::Relaxed) {
                    break;
                }
                thread::spawn(|| {
                    let _ = respond(socket);
                });
            }
        });
        Self {
            listener: address,
            done,
            worker: Some(worker),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}/{path}", self.listener)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(&self.listener);
        let _ = self.worker.take().unwrap().join();
    }
}

fn respond(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut request = String::new();
    let mut reader = BufReader::new(&mut stream);
    reader.read_line(&mut request)?;
    let mut header = String::new();
    while reader.read_line(&mut header)? != 0 && header != "\r\n" {
        header.clear();
    }
    let route = request.split_whitespace().nth(1).unwrap_or("/");
    let (headers, body) = if route == "/download" {
        ("Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=fixture.txt", "rove download".into())
    } else {
        let title = match route {
            "/first" => "first",
            "/second" => "second",
            "/third" => "third",
            _ => "fixture",
        };
        (
            "Content-Type: text/html; charset=utf-8",
            format!(
                r#"<!doctype html><title>{title}</title><main>rove rove{extra}</main>
            <a id="next" href="/second">next</a><a id="download" href="/download">download</a>"#,
                extra = if title == "third" { " rove" } else { "" },
            ),
        )
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\n{headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    Ok(())
}
