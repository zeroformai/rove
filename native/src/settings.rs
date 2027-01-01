//! Zigzag SettingsPage/SearchEngine/Shortcuts port (Zigao Wang, Apache-2.0).
//! The host, rather than a website or renderer, validates and owns preferences.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowsingDataKind {
    History,
    Cache,
    SiteData,
    Downloads,
}

pub const READ_ALOUD_RATES: [i32; 5] = [-3, -1, 0, 1, 3];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shortcut {
    pub key: u32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}
pub const COPY_SCREENSHOT_SHORTCUT: &str = "copyScreenshot";
pub const SWAP_SPLIT_SHORTCUT: &str = "swapSplit";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateSource {
    #[default]
    Github,
    GoogleDrive,
    Gitlab,
}

fn default_update_channel() -> &'static str {
    #[cfg(windows)]
    if crate::updates::running_commit().is_some() {
        return "canary";
    }
    "preview"
}

fn shortcut_defaults() -> impl Iterator<Item = (&'static str, Option<Shortcut>)> {
    [
        ("address", 76, true, false, false),
        ("new", 84, true, false, false),
        ("close", 87, true, false, false),
        ("restore", 84, true, false, true),
        ("cycle", 9, true, false, false),
        ("cyclePrevious", 9, true, false, true),
        ("sidebar", 66, true, false, false),
        ("sidebarFocus", 70, true, false, true),
        ("desk", 220, true, false, true),
        ("settings", 188, true, false, false),
        ("reload", 82, true, false, false),
        ("back", 37, false, true, false),
        ("forward", 39, false, true, false),
        ("find", 70, true, false, false),
        ("reader", 82, true, true, false),
        ("readAloud", 85, true, false, true),
    ]
    .into_iter()
    .map(|(id, key, ctrl, alt, shift)| {
        (
            id,
            Some(Shortcut {
                key,
                ctrl,
                alt,
                shift,
            }),
        )
    })
    .chain([(COPY_SCREENSHOT_SHORTCUT, None), (SWAP_SPLIT_SHORTCUT, None)])
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackingProtection {
    Basic,
    #[default]
    Balanced,
    Strict,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NewTabPosition {
    #[default]
    Bottom,
    AfterCurrent,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SidebarResizeAnimation {
    #[default]
    Standard,
    Full,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub language: String,
    pub website_language: String,
    pub search_engine: String,
    pub custom_search_template: String,
    pub search_suggestions: bool,
    pub horizontal_tabs: bool,
    pub sidebar_right: bool,
    pub sidebar_density: String,
    pub large_space_names: bool,
    pub one_space_per_swipe: bool,
    pub favorites_per_row: u8,
    pub default_page_zoom: f64,
    pub read_aloud_enabled: bool,
    pub read_aloud_rate: i32,
    pub reduce_motion: bool,
    pub animation_overrides: std::collections::BTreeMap<String, bool>,
    pub sidebar_resize_animation: SidebarResizeAnimation,
    pub ask_before_quit: bool,
    pub save_passwords: bool,
    pub autofill: bool,
    pub remember_history: bool,
    pub tracking_protection: TrackingProtection,
    pub font_fingerprint_protection: bool,
    pub permission_defaults: crate::permissions::Defaults,
    pub secure_dns: bool,
    pub web_rtc_address_protection: bool,
    pub devtools_mcp: bool,
    pub codex_access: crate::codex_access::CodexAccess,
    /// Zigzag `TabSleep`: background pages nobody has seen for a while give
    /// their memory back. On unless the user turns it off.
    pub sleep_tabs: bool,
    pub new_tab_position: NewTabPosition,
    pub download_folder: String,
    pub organize_downloads: bool,
    pub workspace_number_hints: bool,
    pub auto_check_updates: bool,
    /// Preview follows versioned GitHub releases. Canary follows packaged pushes.
    pub update_channel: String,
    pub preview_update_source: UpdateSource,
    pub canary_update_source: UpdateSource,
    pub shortcuts: HashMap<String, Option<Shortcut>>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "zh-CN".into(),
            website_language: String::new(),
            search_engine: "google".into(),
            custom_search_template: String::new(),
            search_suggestions: true,
            horizontal_tabs: false,
            sidebar_right: false,
            sidebar_density: "standard".into(),
            large_space_names: true,
            one_space_per_swipe: false,
            favorites_per_row: 4,
            default_page_zoom: 1.0,
            read_aloud_enabled: false,
            read_aloud_rate: 0,
            reduce_motion: false,
            animation_overrides: Default::default(),
            sidebar_resize_animation: SidebarResizeAnimation::Standard,
            ask_before_quit: true,
            save_passwords: true,
            autofill: true,
            remember_history: true,
            tracking_protection: TrackingProtection::default(),
            font_fingerprint_protection: false,
            permission_defaults: crate::permissions::Defaults::default(),
            secure_dns: true,
            web_rtc_address_protection: false,
            devtools_mcp: false,
            codex_access: crate::codex_access::CodexAccess::default(),
            sleep_tabs: true,
            new_tab_position: NewTabPosition::default(),
            download_folder: String::new(),
            organize_downloads: false,
            workspace_number_hints: false,
            auto_check_updates: true,
            update_channel: default_update_channel().into(),
            preview_update_source: UpdateSource::default(),
            canary_update_source: UpdateSource::Gitlab,
            shortcuts: HashMap::new(),
        }
    }
}
pub fn is_settings(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|u| {
        matches!(u.scheme(), "rove" | "era")
            && u.host_str() == Some("settings")
            && u.username().is_empty()
            && u.password().is_none()
            && u.port().is_none()
    })
}
pub fn normalize_settings_url(value: &str) -> Option<String> {
    if !is_settings(value) {
        return None;
    }
    let mut url = url::Url::parse(value).ok()?;
    url.set_scheme("rove").ok()?;
    Some(url.to_string())
}
pub fn settings_url(pane: Option<&str>) -> String {
    match pane {
        Some("translation") => "rove://settings/languages".into(),
        Some(p @ (
            "privacy/permissions/location"
            | "privacy/permissions/camera"
            | "privacy/permissions/microphone"
            | "privacy/permissions/notifications"
            | "privacy/permissions/screen"
        )) => format!("rove://settings/{p}"),
        Some(
            p @ ("appearance" | "appearance/motion" | "spaces" | "passwords" | "privacy" | "ai-agent" | "languages" | "accessibility" | "extensions" | "experimental" | "shortcuts" | "about"),
        ) => format!("rove://settings/{p}"),
        _ => "rove://settings".into(),
    }
}
pub fn valid_template(template: &str) -> bool {
    template.len() <= 8192
        && template.contains("%s")
        && url::Url::parse(&template.replace("%s", "q")).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
impl Settings {
    pub fn update_source(&self) -> UpdateSource {
        if self.update_channel == "canary" {
            match self.canary_update_source {
                UpdateSource::Github => UpdateSource::Gitlab,
                source => source,
            }
        } else {
            self.preview_update_source
        }
    }

    pub fn repair(&mut self) {
        self.normalize_choices();
        if !self.download_folder.is_empty() && !std::path::Path::new(&self.download_folder).is_dir()
        {
            self.download_folder.clear();
        }
        if !self.custom_search_template.is_empty() && !valid_template(&self.custom_search_template)
        {
            self.custom_search_template.clear();
        }
        if ![0, 2, 3, 4].contains(&self.favorites_per_row) {
            self.favorites_per_row = 4;
        }
        if !crate::model::ZOOM_STEPS.contains(&self.default_page_zoom) {
            self.default_page_zoom = 1.0;
        }
        if !READ_ALOUD_RATES.contains(&self.read_aloud_rate) {
            self.read_aloud_rate = 0;
        }
        if self.validate().is_err() {
            self.shortcuts.clear();
        }
    }
    pub fn animation_enabled(&self, id: &str) -> bool {
        self.animation_overrides.get(id).copied().unwrap_or_else(|| {
            !matches!(id, "sidebarResize" | "tabSwitch" | "tabTilt")
                || self.sidebar_resize_animation == SidebarResizeAnimation::Full
        })
    }
    fn normalize_choices(&mut self) {
        self.animation_overrides.retain(|key, _| {
            !key.is_empty() && key.len() <= 64 && key.bytes().all(|c| c.is_ascii_alphanumeric())
        });
        if !matches!(self.language.as_str(), "zh-CN" | "zh-TW" | "en") {
            self.language = "zh-CN".into();
        }
        if !matches!(self.website_language.as_str(),
            "" | "zh-CN" | "zh-TW" | "en-US" | "en-GB" | "ja-JP" | "ko-KR" | "fr-FR" | "de-DE" | "es-ES"
        ) {
            self.website_language.clear();
        }
        if !matches!(self.sidebar_density.as_str(), "compact" | "standard" | "comfortable") {
            self.sidebar_density = "standard".into();
        }
        if self.update_channel != "preview" && self.update_channel != "canary" {
            self.update_channel = "preview".into();
        }
        if self.update_channel == "canary" && self.canary_update_source == UpdateSource::Github {
            self.canary_update_source = UpdateSource::Gitlab;
        }
    }
    pub fn validate(&mut self) -> Result<(), String> {
        self.normalize_choices();
        self.codex_access.normalize();
        if ![
            "google",
            "duckDuckGo",
            "brave",
            "bing",
            "kagi",
            "ecosia",
            "startpage",
            "perplexity",
            "yahoo",
            "baidu",
            "yandex",
            "custom",
        ]
        .contains(&self.search_engine.as_str())
        {
            self.search_engine = "google".into();
        }
        self.custom_search_template = self.custom_search_template.trim().to_string();
        if self.custom_search_template.chars().count() > 2048
            || (!self.custom_search_template.is_empty()
                && !valid_template(&self.custom_search_template))
        {
            return Err("搜索地址需要包含 %s，并使用有效的 HTTP 或 HTTPS 网址".into());
        }
        if ![0, 2, 3, 4].contains(&self.favorites_per_row) {
            return Err("每行网站数量应为自动、2、3 或 4".into());
        }
        if !crate::model::ZOOM_STEPS.contains(&self.default_page_zoom) {
            return Err("默认页面缩放比例无效".into());
        }
        if !READ_ALOUD_RATES.contains(&self.read_aloud_rate) {
            return Err("朗读语速无效".into());
        }
        self.download_folder = self.download_folder.trim().to_string();
        if !self.download_folder.is_empty() {
            let path = std::path::Path::new(&self.download_folder);
            if !path.is_absolute() || !path.is_dir() {
                return Err("请选择已存在的绝对下载目录".into());
            }
        }
        if self
            .shortcuts
            .keys()
            .any(|id| !shortcut_defaults().any(|(key, _)| key == id))
        {
            return Err("未知快捷键操作".into());
        }
        let mut used = vec![];
        for (id, default) in shortcut_defaults() {
            let Some(value) = self.shortcut(id, default) else {
                continue;
            };
            let key = value.key;
            let valid = (65..=90).contains(&key)
                || (48..=57).contains(&key)
                || (112..=123).contains(&key)
                || [
                    9, 32, 33, 34, 35, 36, 37, 38, 39, 40, 186, 187, 188, 189, 190, 191, 192, 219,
                    220, 221, 222,
                ]
                .contains(&key);
            // Downloads, zoom and Reader reload are handled before user bindings.
            let built_in_reserved = matches!(id, COPY_SCREENSHOT_SHORTCUT | SWAP_SPLIT_SHORTCUT) && matches!(
                (value.ctrl, value.alt, value.shift, key),
                (true, false, _, 74 | 187 | 189) | (true, false, false, 48) | (false, false, false, 116)
            );
            if !valid
                || (!value.ctrl && !value.alt && !(112..=123).contains(&key))
                || (value.ctrl && !value.alt && (49..=57).contains(&key))
                || (value.alt && key == 115)
                || built_in_reserved
                || used.contains(&value)
            {
                return Err("快捷键重复或被系统／工作区保留".into());
            }
            used.push(value);
        }
        Ok(())
    }
    fn shortcut(&self, id: &str, default: Option<Shortcut>) -> Option<Shortcut> {
        if let Some(binding) = self.shortcuts.get(id) {
            return binding.clone();
        }
        let default = default?;
        // Leave existing custom shortcuts in place when upgrading to Read Aloud.
        if id == "readAloud" && self.shortcuts.values().any(|binding| binding.as_ref() == Some(&default)) {
            return None;
        }
        Some(default)
    }
    pub fn action(&self, value: &Shortcut) -> Option<String> {
        shortcut_defaults().find_map(|(id, default)| {
            let bound = self.shortcut(id, default);
            (bound.as_ref() == Some(value)).then(|| id.into())
        })
    }
    pub fn search_url(&self, query: &str) -> String {
        if self.search_engine == "custom" && valid_template(&self.custom_search_template) {
            return self.custom_search_template.replace("%s", &encode(query));
        }
        let (base, key) = match self.search_engine.as_str() {
            "duckDuckGo" => ("https://duckduckgo.com/", "q"),
            "brave" => ("https://search.brave.com/search", "q"),
            "bing" => ("https://www.bing.com/search", "q"),
            "kagi" => ("https://kagi.com/search", "q"),
            "ecosia" => ("https://www.ecosia.org/search", "q"),
            "startpage" => ("https://www.startpage.com/sp/search", "query"),
            "perplexity" => ("https://www.perplexity.ai/search", "q"),
            "yahoo" => ("https://search.yahoo.com/search", "p"),
            "baidu" => ("https://www.baidu.com/s", "wd"),
            "yandex" => ("https://yandex.com/search/", "text"),
            _ => ("https://www.google.com/search", "q"),
        };
        format!("{base}?{key}={}", encode(query))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Command, State};
    #[test]
    fn invalid_default_page_zoom_is_rejected_and_repaired() {
        let mut state = State::default();
        let mut settings = Settings { default_page_zoom: 1.2, ..Settings::default() };
        assert!(state.apply(&Command::UpdateSettings { settings: settings.clone() }).is_err());
        assert_eq!(state.settings.default_page_zoom, 1.0);
        settings.repair();
        assert_eq!(settings.default_page_zoom, 1.0);
    }
    #[test]
    fn interface_language_survives_session_repair_and_defaults_safely() {
        let mut state = State::default();
        let mut settings: Settings = serde_json::from_str(r#"{"searchEngine":"bing"}"#).unwrap();
        assert_eq!(settings.language, "zh-CN");
        assert!(settings.website_language.is_empty());
        settings.website_language = "ja-JP".into();
        assert_eq!(settings_url(Some("translation")), settings_url(Some("languages")));
        assert_eq!(settings_url(Some("appearance/motion")), "rove://settings/appearance/motion");
        settings.language = "en".into();
        state.apply(&Command::UpdateSettings { settings }).unwrap();

        let mut restored: State = serde_json::from_value(serde_json::to_value(&state).unwrap()).unwrap();
        restored.repair();
        assert_eq!(restored.settings.language, "en");
        assert_eq!(restored.settings.website_language, "ja-JP");
        restored.settings.website_language = "--invalid-flag".into();
        restored.settings.language = "zh-TW".into();
        restored.repair();
        assert_eq!(restored.settings.language, "zh-TW");
        assert!(restored.settings.website_language.is_empty());

        restored.settings.language = "invalid".into();
        restored.repair();
        assert_eq!(restored.settings.language, "zh-CN");
        assert_eq!(restored.settings.search_engine, "bing");
    }
    #[test]
    fn search_engines_encode_queries_and_reject_unsafe_templates() {
        let mut s = Settings::default();
        for engine in [
            "google",
            "duckDuckGo",
            "brave",
            "bing",
            "kagi",
            "ecosia",
            "startpage",
            "perplexity",
            "yahoo",
            "baidu",
            "yandex",
        ] {
            s.search_engine = engine.into();
            let u = url::Url::parse(&s.search_url("中文 &+#?")).unwrap();
            assert_eq!(u.query_pairs().next().unwrap().1, "中文 &+#?");
        }
        s.search_engine = "custom".into();
        s.custom_search_template = "https://example.com/find/%s?q=%s".into();
        assert!(s.search_url("a/b&c").contains("a%2Fb%26c"));
        for template in [
            "javascript:%s",
            "file:///C:/%s",
            "https://example.com/no-placeholder",
            "https://a:b@example.com/?q=%s",
        ] {
            assert!(!valid_template(template));
        }
        s.custom_search_template = String::new();
        assert!(s.search_url("abc").starts_with("https://www.google.com/"));
    }
    #[test]
    fn settings_tabs_reuse_across_spaces_and_survive_session_repair() {
        let mut state = State::default();
        state
            .apply(&Command::OpenSettings {
                pane: Some("privacy".into()),
            })
            .unwrap();
        let id = state.active_tab.clone();
        state
            .apply(&Command::SwitchSpace { id: "work".into() })
            .unwrap();
        state.apply(&Command::OpenSettings { pane: None }).unwrap();
        assert_eq!(state.active_tab, id);
        assert_eq!(state.active().unwrap().url, "rove://settings/privacy");
        state
            .apply(&Command::SettingsPane {
                id: id.clone(),
                pane: "accessibility".into(),
            })
            .unwrap();
        assert_eq!(state.active().unwrap().url, "rove://settings/accessibility");
        state
            .apply(&Command::SettingsPane {
                id: id.clone(),
                pane: "privacy".into(),
            })
            .unwrap();
        state.settings.search_engine = "baidu".into();
        state.settings.reduce_motion = true;
        state.settings.sidebar_resize_animation = SidebarResizeAnimation::Full;
        assert_eq!(
            crate::model::normalize("era://settings/privacy").unwrap(),
            "rove://settings/privacy"
        );
        let tab = state.tabs.iter_mut().find(|t| t.id == id).unwrap();
        tab.url = "era://settings/privacy".into();
        let mut closed = tab.clone();
        closed.id = "legacy-closed-settings".into();
        closed.url = "era://settings/shortcuts".into();
        state.closed.push(closed);
        let mut restored: State =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        restored.repair();
        assert_eq!(restored.active().unwrap().url, "rove://settings/privacy");
        assert_eq!(
            restored.closed.last().unwrap().url,
            "rove://settings/shortcuts"
        );
        assert_eq!(restored.settings.search_engine, "baidu");
        assert!(restored.settings.reduce_motion);
        assert_eq!(restored.settings.sidebar_resize_animation, SidebarResizeAnimation::Full);
    }
    #[test]
    fn animation_overrides_survive_session_restore_and_override_the_preset() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.animation_enabled("sidebarResize"));
        assert!(settings.animation_enabled("splitSwap"));
        settings.animation_overrides.insert("sidebarResize".into(), true);
        settings.animation_overrides.insert("splitSwap".into(), false);
        let mut state = State::default();
        state.apply(&Command::UpdateSettings { settings }).unwrap();
        let mut saved: State = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        saved.repair();
        assert!(saved.settings.animation_enabled("sidebarResize"));
        assert!(!saved.settings.animation_enabled("splitSwap"));
        assert!(!saved.settings.animation_enabled("tabTilt"));
    }
    #[test]
    fn workspace_preferences_default_to_off_and_round_trip() {
        let legacy: Settings = serde_json::from_str(r#"{"sleepTabs":true}"#).unwrap();
        assert!(!legacy.workspace_number_hints);
        assert!(!legacy.one_space_per_swipe);
        let mut state = State::default();
        let mut settings = state.settings.clone();
        settings.workspace_number_hints = true;
        settings.one_space_per_swipe = true;
        state.apply(&Command::UpdateSettings { settings }).unwrap();
        let stored = serde_json::to_value(&state).unwrap();
        assert_eq!(stored["settings"]["workspaceNumberHints"], true);
        assert_eq!(stored["settings"]["oneSpacePerSwipe"], true);
        let restored: State = serde_json::from_value(stored).unwrap();
        assert!(restored.settings.workspace_number_hints);
        assert!(restored.settings.one_space_per_swipe);
    }
    #[test]
    fn shortcut_validation_is_atomic_and_has_one_owner() {
        let mut state = State::default();
        let mut next = state.settings.clone();
        next.shortcuts
            .insert("new".into(), shortcut_defaults().next().unwrap().1);
        assert!(state
            .apply(&Command::UpdateSettings { settings: next })
            .is_err());
        assert!(state.settings.shortcuts.is_empty());
        let mut next = state.settings.clone();
        let combo = Shortcut {
            key: 89,
            ctrl: true,
            alt: false,
            shift: true,
        };
        next.shortcuts.insert("new".into(), Some(combo.clone()));
        next.validate().unwrap();
        assert_eq!(next.action(&combo).as_deref(), Some("new"));
        next.shortcuts.insert("new".into(), None);
        assert!(next.action(&combo).is_none());
    }
    #[test]
    fn find_shortcut_defaults_to_ctrl_f_and_keeps_the_table_valid() {
        let settings = Settings::default();
        let ctrl_f = Shortcut {
            key: 70,
            ctrl: true,
            alt: false,
            shift: false,
        };
        assert_eq!(settings.action(&ctrl_f).as_deref(), Some("find"));
        // The defaults must stay a valid, duplicate-free binding set that the
        // settings page can render and the page accelerator can dispatch.
        let mut validated = Settings::default();
        validated.validate().unwrap();
        // A user may unbind it, like any other shortcut.
        let mut unbound = Settings::default();
        unbound.shortcuts.insert("find".into(), None);
        assert!(unbound.action(&ctrl_f).is_none());
        assert_eq!(
            unbound
                .action(&Shortcut {
                    key: 76,
                    ctrl: true,
                    alt: false,
                    shift: false
                })
                .as_deref(),
            Some("address")
        );
    }
    #[test]
    fn read_aloud_does_not_replace_an_existing_custom_shortcut() {
        let mut settings = Settings::default();
        let binding = Shortcut { key: 85, ctrl: true, alt: false, shift: true };
        assert_eq!(settings.action(&binding).as_deref(), Some("readAloud"));
        settings.shortcuts.insert("new".into(), Some(binding.clone()));
        settings.repair();
        assert_eq!(settings.action(&binding).as_deref(), Some("new"));
    }
    #[test]
    fn screenshot_shortcut_is_optional_and_survives_settings_repair() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        let binding = Shortcut { key: 89, ctrl: true, alt: false, shift: true };
        assert!(settings.action(&binding).is_none());
        settings.shortcuts.insert(COPY_SCREENSHOT_SHORTCUT.into(), Some(binding.clone()));
        let mut restored: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        restored.repair();
        assert_eq!(restored.action(&binding).as_deref(), Some(COPY_SCREENSHOT_SHORTCUT));

        let zoom = Shortcut { key: 187, ctrl: true, alt: false, shift: false };
        restored.shortcuts.insert(COPY_SCREENSHOT_SHORTCUT.into(), Some(zoom));
        assert!(restored.validate().is_err());

        restored.shortcuts.insert(COPY_SCREENSHOT_SHORTCUT.into(), None);
        restored.validate().unwrap();
        assert!(restored.action(&binding).is_none());
    }
    #[test]
    fn split_swap_shortcut_is_unbound_by_default_and_checks_conflicts() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        let binding = Shortcut { key: 89, ctrl: true, alt: false, shift: true };
        assert!(settings.action(&binding).is_none());
        settings.shortcuts.insert(SWAP_SPLIT_SHORTCUT.into(), Some(binding.clone()));
        settings.validate().unwrap();
        let mut restored: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        restored.repair();
        assert_eq!(restored.action(&binding).as_deref(), Some(SWAP_SPLIT_SHORTCUT));

        for key in [74, 187, 189, 48, 76] {
            restored.shortcuts.insert(SWAP_SPLIT_SHORTCUT.into(), Some(Shortcut { key, ctrl: true, alt: false, shift: false }));
            assert!(restored.validate().is_err(), "conflicting key {key}");
        }

        restored.shortcuts.insert(SWAP_SPLIT_SHORTCUT.into(), None);
        restored.validate().unwrap();
        assert!(restored.action(&binding).is_none());
    }

    #[test]
    fn horizontal_tabs_preserve_the_vertical_sidebar_preference() {
        let mut settings: Settings = serde_json::from_str(r#"{"sidebarRight":true}"#).unwrap();
        assert!(!settings.horizontal_tabs);
        settings.horizontal_tabs = true;
        let saved = serde_json::to_value(settings).unwrap();
        assert_eq!(saved["horizontalTabs"], true);
        assert_eq!(saved["sidebarRight"], true);
    }

    #[test]
    fn automatic_update_checks_default_on_and_preserve_opt_out() {
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert!(legacy.auto_check_updates);
        let settings: Settings = serde_json::from_str(r#"{"autoCheckUpdates":false}"#).unwrap();
        assert_eq!(serde_json::to_value(settings).unwrap()["autoCheckUpdates"], false);
    }

    #[test]
    fn update_channel_defaults_to_preview_and_drops_unknown_values() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.update_channel, "preview");
        let mut settings: Settings = serde_json::from_str(r#"{"updateChannel":"canary"}"#).unwrap();
        settings.validate().unwrap();
        assert_eq!(settings.update_channel, "canary");
        let mut settings: Settings = serde_json::from_str(r#"{"updateChannel":"nightly"}"#).unwrap();
        settings.validate().unwrap();
        assert_eq!(settings.update_channel, "preview");
    }
    #[test]
    fn canary_defaults_to_gitlab_and_never_downloads_from_github() {
        let settings: Settings = serde_json::from_str(r#"{"updateChannel":"canary"}"#).unwrap();
        assert_eq!(settings.canary_update_source, UpdateSource::Gitlab);
        assert_eq!(settings.update_source(), UpdateSource::Gitlab);
        let mut legacy: Settings = serde_json::from_str(
            r#"{"updateChannel":"canary","canaryUpdateSource":"github"}"#,
        ).unwrap();
        assert_eq!(legacy.update_source(), UpdateSource::Gitlab);
        legacy.validate().unwrap();
        assert_eq!(legacy.canary_update_source, UpdateSource::Gitlab);
        let drive: Settings = serde_json::from_str(
            r#"{"updateChannel":"canary","canaryUpdateSource":"googleDrive"}"#,
        ).unwrap();
        assert_eq!(drive.update_source(), UpdateSource::GoogleDrive);
    }
    #[test]
    fn deleting_space_keeps_shared_favorites_and_breaks_stale_splits() {
        let mut state = State::default();
        let favorites = state.favorites.len();
        state
            .apply(&Command::OpenSettings {
                pane: Some("spaces".into()),
            })
            .unwrap();
        state
            .apply(&Command::ReorderSpace {
                id: "studio".into(),
                before: "work".into(),
                after: false,
            })
            .unwrap();
        assert_eq!(state.spaces[1].id, "studio");
        state
            .apply(&Command::DeleteSpace {
                id: "personal".into(),
            })
            .unwrap();
        assert_eq!(state.favorites.len(), favorites);
        assert!(state.tabs.iter().all(|t| t.space_id != "personal"));
        assert!(state
            .pins
            .iter()
            .all(|p| p.space_id.as_deref() != Some("personal")));
        assert!(state.active().is_some());
        state
            .apply(&Command::DeleteSpace {
                id: "studio".into(),
            })
            .unwrap();
        assert!(state
            .apply(&Command::DeleteSpace { id: "work".into() })
            .is_err());
    }
}
