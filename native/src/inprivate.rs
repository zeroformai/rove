use crate::model::{Command, State};
use std::{path::PathBuf, sync::OnceLock};
use windows::core::{Interface, BOOL};
use wry::WebViewExtWindows;

const FLAG: &str = "--inprivate";

// A process owns one window. Never take this flag from a renderer or saved state.
pub fn enabled() -> bool {
    static PRIVATE: OnceLock<bool> = OnceLock::new();
    *PRIVATE.get_or_init(|| std::env::args_os().nth(1).is_some_and(|arg| arg == FLAG))
}

pub fn launch(horizontal_tabs: bool) -> std::io::Result<()> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg(FLAG);
    command.env("ROVE_PRIVATE_HORIZONTAL_TABS", if horizontal_tabs { "1" } else { "0" });
    command.spawn()?;
    Ok(())
}

const CLEANUP: &str = "--inprivate-profile-owner";

fn directory(id: uuid::Uuid) -> PathBuf {
    std::env::temp_dir().join(format!("Rove-InPrivate-{id}"))
}

// Keep the write end open until the browser process exits. EOF also covers crashes.
// The helper creates its own directory and never accepts a deletion path.
pub struct Profile {
    pub path: PathBuf,
    _lease: std::process::ChildStdin,
}

impl Profile {
    pub fn create() -> std::io::Result<Self> {
        use std::{io::Read, os::windows::process::CommandExt, process::Stdio};
        let mut child = std::process::Command::new(std::env::current_exe()?)
            .arg(CLEANUP)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut id = [0; 16];
        child.stdout.take().unwrap().read_exact(&mut id)?;
        Ok(Self {
            path: directory(uuid::Uuid::from_bytes(id)),
            _lease: child.stdin.take().unwrap(),
        })
    }
}

pub fn run_helper() -> bool {
    use std::io::{self, Write};
    if !std::env::args_os().nth(1).is_some_and(|arg| arg == CLEANUP) {
        return false;
    }
    let id = uuid::Uuid::new_v4();
    let path = directory(id);
    if std::fs::create_dir(&path).is_err() {
        return true;
    }
    let mut pipe = io::stdout().lock();
    if pipe
        .write_all(id.as_bytes())
        .and_then(|_| pipe.flush())
        .is_ok()
    {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
    }
    for _ in 0..150 {
        match std::fs::remove_dir_all(&path) {
            Ok(()) => return true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
    eprintln!("Rove: unable to remove temporary InPrivate profile");
    true
}

pub fn state() -> State {
    let mut state = State::first_run();
    state.onboarding.completed = true;
    state.spaces.truncate(1);
    state.spaces[0].name = "InPrivate".into();
    state.spaces[0].color = "graphite".into();
    state.pin_layouts.clear();
    state.theme = "dark".into();
    state.settings.horizontal_tabs = std::env::var("ROVE_PRIVATE_HORIZONTAL_TABS").as_deref() == Ok("1");
    state.settings.remember_history = false;
    state.settings.autofill = false;
    state.settings.save_passwords = false;
    state.settings.search_suggestions = false;
    state.settings.auto_check_updates = false;
    state.settings.ask_before_quit = false;
    state
}

pub fn blocked(command: &Command) -> bool {
    use Command::*;
    if let New { url } | Navigate { url, .. } | OpenAfter { url, .. } = command {
        return crate::settings::is_settings(url.trim()) || crate::history::is_history(url.trim());
    }
    matches!(
        command,
        Pin { .. }
            | PinBookmark { .. }
            | FavoriteTab { .. }
            | SaveFavorite { .. }
            | MoveFavorite { .. }
            | RemoveFavorite { .. }
            | PlacePin { .. }
            | CreatePinFolder { .. }
            | RenamePinFolder { .. }
            | CollapsePinFolder { .. }
            | RemovePinFolder { .. }
            | Move { .. }
            | PlaceTab { .. }
            | SwitchSpace { .. }
            | CreateSpace { .. }
            | UpdateSpace { .. }
            | ReorderSpace { .. }
            | DeleteSpace { .. }
            | Theme
            | Glass { .. }
            | UpdateNewTab { .. }
            | OpenHistory
            | History { .. }
            | HistoryPage { .. }
            | HistoryEdit { .. }
            | OpenSettings { .. }
            | UpdateSettings { .. }
            | OnboardingOpen
            | OnboardingAdvance { .. }
            | OnboardingBack { .. }
            | ImportScan
            | ImportRun { .. }
            | ImportPasswords
            | OpenEdgePasswords
            | UpdateCodexAccess { .. }
            | CodexShareTab { .. }
            | McpCopyConfig { .. }
            | Restart
            | UpdateInstall { .. }
            | ChooseExtension
            | PrepareChromeStoreTab { .. }
            | PrepareChromeStoreExtension { .. }
            | OpenExtensionTab { .. }
            | Suggest { .. }
    )
}

pub fn verify(view: &wry::WebView) -> windows::core::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_13;
    if enabled() {
        let mut private = BOOL::default();
        unsafe {
            view.webview()
                .cast::<ICoreWebView2_13>()?
                .Profile()?
                .IsInPrivateModeEnabled(&mut private)?;
        }
        if !private.as_bool() {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
    }
    Ok(())
}

// Use the shell's implicit AppID so installed shortcuts and running windows agree.
// Called on the UI thread after WebView2 has initialized COM.
pub fn register_task() -> windows::core::Result<()> {
    use windows::{
        core::{GUID, HSTRING},
        Win32::{
            Foundation::PROPERTYKEY,
            System::Com::{CoCreateInstance, StructuredStorage::PROPVARIANT, CLSCTX_INPROC_SERVER},
            UI::Shell::{
                Common::{IObjectArray, IObjectCollection},
                DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW,
                PropertiesSystem::IPropertyStore,
                ShellLink,
            },
        },
    };
    const TITLE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9),
        pid: 2,
    };
    let exe = HSTRING::from(
        std::env::current_exe()
            .map_err(|_| windows::Win32::Foundation::E_FAIL)?
            .as_os_str(),
    );
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&exe)?;
        link.SetArguments(&HSTRING::from(FLAG))?;
        link.SetIconLocation(&exe, 0)?;
        let props: IPropertyStore = link.cast()?;
        props.SetValue(&TITLE, &PROPVARIANT::from("新建 InPrivate 窗口(&I)"))?;
        props.Commit()?;
        let tasks: IObjectCollection =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        tasks.AddObject(&link)?;
        let list: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        let _: IObjectArray = list.BeginList(&mut 0)?;
        let result = list.AddUserTasks(&tasks).and_then(|_| list.CommitList());
        if result.is_err() {
            let _ = list.AbortList();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_window_and_restricted_commands() {
        let mut s = state();
        assert_eq!(s.spaces.len(), 1);
        assert_eq!(s.spaces[0].name, "InPrivate");
        assert_eq!(s.theme, "dark");
        assert!(s.onboarding.completed && s.pins.is_empty() && s.favorites.is_empty());
        assert!(!s.settings.remember_history && !s.settings.autofill && !s.settings.save_passwords);
        assert_eq!(s.tabs.len(), 1);
        assert!(!s.tabs[0].pinned);
        assert_eq!(s.tabs[0].url, "era://newtab");
        s.new_tab("https://example.com").unwrap();
        for command in [
            Command::Pin { id: None },
            Command::FavoriteTab {
                id: s.active_tab.clone(),
                before: None,
            },
            Command::DeleteSpace {
                id: s.active_space.clone(),
            },
            Command::Theme,
            Command::History { query: "private".into(), ticket: Some(1) },
            Command::Suggest { query: "private".into(), ticket: 1 },
            Command::New {
                url: "rove://settings".into(),
            },
            Command::UpdateSettings {
                settings: Default::default(),
            },
        ] {
            assert!(blocked(&command), "{command:?}");
        }
        assert!(!blocked(&Command::New {
            url: "https://example.com".into()
        }));
    }
}
