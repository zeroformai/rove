// Ported from Zigzag SettingsView, SettingsPage, SearchEngine and Shortcuts.
// Copyright 2026 Zigao Wang. Apache-2.0; adapted for Windows and Vue.
import { animationOverridesFor, type AnimationOverrides } from "./animations";
import { DEFAULT_INTERFACE_LANGUAGE, interfaceLanguage, type InterfaceLanguage } from "./language";
import { permissionKinds, sitePermissionOrder, type PermissionDefault, type PermissionKind } from "./permissions";
import type { CodexAccess } from "./codex-access";

export const SETTINGS_PANES = [
  {
    id: "general",
    title: "通用",
    icon: "settings",
    keywords: "general 搜索 窗口 下载",
  },
  {
    id: "appearance",
    title: "外观",
    icon: "sun",
    keywords: "appearance",
  },
  {
    id: "spaces",
    title: "工作区",
    icon: "spaces",
    keywords: "spaces 空间 颜色 玻璃",
  },
  {
    id: "passwords",
    title: "密码",
    icon: "key",
    keywords: "passwords 自动填充",
  },
  {
    id: "privacy",
    title: "隐私",
    icon: "shield",
    keywords: "privacy 历史 cookies 缓存",
  },
  {
    id: "ai-agent",
    title: "AI Agent",
    icon: "agent",
    keywords: "mcp claude cursor vscode codex website access whitelist blacklist allowlist blocklist 网站访问",
  },
  {
    id: "languages",
    title: "语言",
    icon: "translate",
    keywords: "languages locale translation spell check 語言 翻譯 拼字檢查",
  },
  {
    id: "accessibility",
    title: "无障碍",
    icon: "accessibility",
    keywords: "accessibility a11y 无障碍",
  },
  {
    id: "extensions",
    title: "扩展",
    icon: "extension",
    keywords: "extensions 插件",
  },
  {
    id: "experimental",
    title: "实验性",
    icon: "flask",
    keywords: "experimental 实验性 實驗性",
  },
  {
    id: "shortcuts",
    title: "快捷键",
    icon: "keyboard",
    keywords: "shortcuts keyboard 键盘",
  },
  {
    id: "about",
    title: "关于 Rove",
    icon: "info",
    keywords: "about version automatically check for updates 自动检查更新 preview canary github google drive 关于 版本 软件更新 检查更新 更新通道",
  },
] as const;
export type SettingsPane = (typeof SETTINGS_PANES)[number]["id"];
export const SEARCH_ENGINES = [
  ["google", "Google", "https://www.google.com/search?q=%s"],
  ["duckDuckGo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"],
  ["brave", "Brave Search", "https://search.brave.com/search?q=%s"],
  ["bing", "Bing", "https://www.bing.com/search?q=%s"],
  ["kagi", "Kagi", "https://kagi.com/search?q=%s"],
  ["ecosia", "Ecosia", "https://www.ecosia.org/search?q=%s"],
  ["startpage", "Startpage", "https://www.startpage.com/sp/search?query=%s"],
  ["perplexity", "Perplexity", "https://www.perplexity.ai/search?q=%s"],
  ["yahoo", "Yahoo", "https://search.yahoo.com/search?p=%s"],
  ["baidu", "百度", "https://www.baidu.com/s?wd=%s"],
  ["yandex", "Yandex", "https://yandex.com/search/?text=%s"],
  ["custom", "自定义", ""],
] as const;
export interface Shortcut {
  key: number;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
}
const combo = (
  key: number,
  ctrl = true,
  shift = false,
  alt = false,
): Shortcut => ({ key, ctrl, shift, alt });
export const SHORTCUTS = [
  { id: "address", title: "编辑地址", group: "浏览", value: combo(76) },
  { id: "find", title: "页内查找", group: "浏览", value: combo(70) },
  { id: "reader", title: "阅读模式", group: "浏览", value: combo(82, true, false, true) },
  { id: "readAloud", title: "文本朗读", group: "浏览", value: combo(85, true, true) },
  { id: "copyScreenshot", title: "复制网页截图", group: "浏览", value: null },
  { id: "swapSplit", title: "对调左右分屏", group: "标签页", value: null },
  { id: "new", title: "新建标签页", group: "标签页", value: combo(84) },
  { id: "close", title: "关闭标签页", group: "标签页", value: combo(87) },
  {
    id: "restore",
    title: "重新打开关闭的标签页",
    group: "标签页",
    value: combo(84, true, true),
  },
  { id: "cycle", title: "下一个标签页", group: "标签页", value: combo(9) },
  {
    id: "cyclePrevious",
    title: "上一个标签页",
    group: "标签页",
    value: combo(9, true, true),
  },
  { id: "sidebar", title: "显示或隐藏侧栏", group: "窗口", value: combo(66) },
  { id: "sidebarFocus", title: "完全收起或展开侧栏", group: "窗口", value: combo(70, true, true) },
  {
    id: "desk",
    title: "全部标签页",
    group: "窗口",
    value: combo(220, true, true),
  },
  { id: "settings", title: "打开设置", group: "窗口", value: combo(188) },
  { id: "reload", title: "刷新网页", group: "浏览", value: combo(82) },
  {
    id: "back",
    title: "后退",
    group: "浏览",
    value: combo(37, false, false, true),
  },
  {
    id: "forward",
    title: "前进",
    group: "浏览",
    value: combo(39, false, false, true),
  },
] as const;
export const READ_ALOUD_RATES = [[-3, "较慢"], [-1, "稍慢"], [0, "标准语速"], [1, "稍快"], [3, "较快"]] as const;
export const SIDEBAR_DENSITIES = [
  ["compact", "紧凑"],
  ["standard", "标准"],
  ["comfortable", "宽松"],
] as const;
export type SidebarDensity = (typeof SIDEBAR_DENSITIES)[number][0];
export const SIDEBAR_DENSITY_STORAGE_KEY = "rove.sidebarDensity";

export function sidebarDensityFor(value: unknown): SidebarDensity {
  return value === "compact" || value === "comfortable" ? value : "standard";
}
// Matches the page zoom steps used by the native host.
export const PAGE_ZOOM_STEPS: readonly number[] = [
  0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3,
];

export const TRACKING_PROTECTION_LEVELS = [["basic", "基础"], ["balanced", "平衡"], ["strict", "严格"]] as const;
export const BROWSING_DATA_OPTIONS = [
  ["history", "浏览历史"],
  ["cache", "缓存的图片和文件"],
  ["siteData", "Cookie 和网站数据"],
  ["downloads", "已结束的下载记录"],
] as const;
export type BrowsingDataKind = (typeof BROWSING_DATA_OPTIONS)[number][0];

export interface Settings {
  language: InterfaceLanguage;
  websiteLanguage: WebsiteLanguage;
  searchEngine: string;
  customSearchTemplate: string;
  searchSuggestions: boolean;
  horizontalTabs: boolean;
  sidebarRight: boolean;
  sidebarDensity: SidebarDensity;
  largeSpaceNames: boolean;
  oneSpacePerSwipe: boolean;
  favoritesPerRow: number;
  defaultPageZoom: number;
  readAloudEnabled: boolean;
  readAloudRate: number;
  reduceMotion: boolean;
  animationOverrides: AnimationOverrides;
  sidebarResizeAnimation: "standard" | "full";
  askBeforeQuit: boolean;
  savePasswords: boolean;
  autofill: boolean;
  rememberHistory: boolean;
  trackingProtection: (typeof TRACKING_PROTECTION_LEVELS)[number][0];
  fontFingerprintProtection: boolean;
  permissionDefaults: Record<PermissionKind, PermissionDefault>;
  secureDns: boolean;
  webRtcAddressProtection: boolean;
  devtoolsMcp: boolean;
  codexAccess: CodexAccess;
  /** Background pages give their memory back after a while, as Zigzag's TabSleep. */
  sleepTabs: boolean;
  newTabPosition: "bottom" | "afterCurrent";
  downloadFolder: string;
  organizeDownloads: boolean;
  workspaceNumberHints: boolean;
  /** Preview follows versioned GitHub releases. Canary follows packaged pushes. */
  autoCheckUpdates: boolean;
  updateChannel: "preview" | "canary";
  previewUpdateSource: UpdateSource;
  canaryUpdateSource: UpdateSource;
  shortcuts: Record<string, Shortcut | null>;
}
export const defaultSettings = (): Settings => ({
  language: DEFAULT_INTERFACE_LANGUAGE,
  websiteLanguage: "",
  searchEngine: "google",
  customSearchTemplate: "",
  searchSuggestions: true,
  horizontalTabs: false,
  sidebarRight: false,
  sidebarDensity: "standard",
  largeSpaceNames: true,
  oneSpacePerSwipe: false,
  favoritesPerRow: 4,
  defaultPageZoom: 1,
  readAloudEnabled: false,
  readAloudRate: 0,
  reduceMotion: false,
  animationOverrides: {},
  sidebarResizeAnimation: "standard",
  askBeforeQuit: true,
  savePasswords: true,
  autofill: true,
  rememberHistory: true,
  trackingProtection: "balanced",
  fontFingerprintProtection: false,
  permissionDefaults: { camera: "ask", microphone: "ask", location: "ask", notifications: "ask", screen: "ask" },
  secureDns: true,
  webRtcAddressProtection: false,
  devtoolsMcp: false,
  codexAccess: { allowAll: false, allowlist: [], blocklist: [] },
  sleepTabs: true,
  newTabPosition: "bottom",
  downloadFolder: "",
  organizeDownloads: false,
  workspaceNumberHints: false,
  autoCheckUpdates: true,
  updateChannel: "preview",
  previewUpdateSource: "github",
  canaryUpdateSource: "gitlab",
  shortcuts: {},
});
export const WEBSITE_LANGUAGES = [
  ["", "跟随系统"], ["zh-CN", "简体中文"], ["zh-TW", "繁體中文"],
  ["en-US", "English (US)"], ["en-GB", "English (UK)"], ["ja-JP", "日本語"],
  ["ko-KR", "한국어"], ["fr-FR", "Français"], ["de-DE", "Deutsch"], ["es-ES", "Español"],
] as const;
export type WebsiteLanguage = (typeof WEBSITE_LANGUAGES)[number][0];

export const UPDATE_CHANNELS = [
  ["preview", "Preview"],
  ["canary", "Canary"],
] as const;
export type UpdateChannel = Settings["updateChannel"];
export const UPDATE_SOURCES = [
  ["github", "GitHub"],
  ["googleDrive", "Google Drive"],
  ["gitlab", "GitLab"],
] as const;
export const CANARY_UPDATE_SOURCES = [
  ["googleDrive", "Google Drive"],
  ["gitlab", "GitLab"],
] as const;
export type UpdateSource = (typeof UPDATE_SOURCES)[number][0];
export function isUpdateSource(source: unknown): source is UpdateSource {
  return UPDATE_SOURCES.some(([id]) => id === source);
}
export function updateSourcesFor(channel: UpdateChannel) {
  return channel === "canary" ? CANARY_UPDATE_SOURCES : UPDATE_SOURCES;
}
export function isUpdateSourceFor(channel: UpdateChannel, source: unknown): source is UpdateSource {
  return updateSourcesFor(channel).some(([id]) => id === source);
}
export function updateSourceFor(settings: Settings): UpdateSource {
  if (settings.updateChannel === "canary") {
    return settings.canaryUpdateSource === "github" ? "gitlab" : settings.canaryUpdateSource;
  }
  return settings.previewUpdateSource;
}
export function updateChannelDetail(channel: UpdateChannel): string {
  return channel === "canary"
    ? "Canary 跟随 GitLab main 分支的最新构建。"
    : "Preview 跟随带版本号的正式发布和预发布。";
}
export function settingsFor(value?: Partial<Settings>): Settings {
  const settings = { ...defaultSettings(), ...value };
  settings.codexAccess = { allowAll: false, allowlist: [], blocklist: [], ...value?.codexAccess };
  if (settings.trackingProtection !== "basic" && settings.trackingProtection !== "strict") {
    settings.trackingProtection = "balanced";
  }
  settings.fontFingerprintProtection = settings.fontFingerprintProtection === true;
  settings.permissionDefaults = { ...settings.permissionDefaults };
  for (const kind of permissionKinds) {
    if (settings.permissionDefaults[kind] !== "block") settings.permissionDefaults[kind] = "ask";
  }
  settings.language = interfaceLanguage(settings.language);
  if (!WEBSITE_LANGUAGES.some(([id]) => id === settings.websiteLanguage)) settings.websiteLanguage = "";
  settings.horizontalTabs = settings.horizontalTabs === true;
  settings.sidebarRight = settings.sidebarRight === true;
  settings.sidebarDensity = sidebarDensityFor(settings.sidebarDensity);
  settings.oneSpacePerSwipe = settings.oneSpacePerSwipe === true;
  settings.animationOverrides = animationOverridesFor(value?.animationOverrides);
  if (settings.sidebarResizeAnimation !== "full") settings.sidebarResizeAnimation = "standard";
  settings.secureDns = settings.secureDns !== false;
  if (!PAGE_ZOOM_STEPS.includes(settings.defaultPageZoom)) settings.defaultPageZoom = 1;
  settings.readAloudEnabled = settings.readAloudEnabled === true;
  settings.workspaceNumberHints = settings.workspaceNumberHints === true;
  if (!READ_ALOUD_RATES.some(([rate]) => rate === settings.readAloudRate)) settings.readAloudRate = 0;
  settings.autoCheckUpdates = settings.autoCheckUpdates !== false;
  settings.updateChannel = settings.updateChannel === "canary" ? "canary" : "preview";
  if (!isUpdateSourceFor("preview", settings.previewUpdateSource)) settings.previewUpdateSource = "github";
  if (!isUpdateSourceFor("canary", settings.canaryUpdateSource)) settings.canaryUpdateSource = "gitlab";
  return settings;
}
export function isSettingsUrl(value = ""): boolean {
  try {
    const u = new URL(value);
    return (
      (u.protocol === "rove:" || u.protocol === "era:") &&
      u.hostname === "settings" &&
      !u.username &&
      !u.password &&
      !u.port
    );
  } catch {
    return false;
  }
}
export function normalizeSettingsUrl(value: string): string {
  if (!/^(?:rove|era):/i.test(value) || !isSettingsUrl(value)) return value;
  const url = new URL(value);
  url.protocol = "rove:";
  return url.href;
}
export function settingsPane(value: string): SettingsPane {
  const path = isSettingsUrl(value)
    ? new URL(value).pathname.split("/").filter(Boolean)[0]
    : "";
  if (path === "translation") return "languages"; // Old bookmarks and restored sessions.
  return SETTINGS_PANES.find((pane) => pane.id === path)?.id || "general";
}
export const MOTION_SETTINGS_PATH = "appearance/motion";
export type SettingsPath = SettingsPane | PermissionSettingsPath | typeof MOTION_SETTINGS_PATH;
export type PermissionSettingsPath = `privacy/permissions/${PermissionKind}`;

export function settingsPermission(value: string): PermissionKind | undefined {
  if (!isSettingsUrl(value)) return;
  const path = new URL(value).pathname;
  return sitePermissionOrder.find((kind) => path === `/privacy/permissions/${kind}`);
}

export function isMotionSettings(value: string): boolean {
  return isSettingsUrl(value) && new URL(value).pathname === "/" + MOTION_SETTINGS_PATH;
}

export function settingsUrl(pane: SettingsPath = "general"): string {
  return `rove://settings${pane === "general" ? "" : "/" + pane}`;
}
export function validSearchTemplate(template: string): boolean {
  if (!template.includes("%s") || template.length > 2048) return false;
  try {
    const u = new URL(template.replaceAll("%s", "q"));
    return (
      /^https?:$/.test(u.protocol) && !!u.hostname && !u.username && !u.password
    );
  } catch {
    return false;
  }
}
export function searchUrl(query: string, settings?: Partial<Settings>): string {
  const s = settingsFor(settings);
  const engine =
    SEARCH_ENGINES.find(([id]) => id === s.searchEngine) || SEARCH_ENGINES[0];
  const template =
    engine[0] === "custom" && validSearchTemplate(s.customSearchTemplate)
      ? s.customSearchTemplate
      : engine[2] || SEARCH_ENGINES[0][2];
  return template.replaceAll(
    "%s",
    encodeURIComponent(query).replace(
      /[!'()*]/g,
      (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`,
    ),
  );
}
export function searchName(settings?: Partial<Settings>): string {
  return (
    SEARCH_ENGINES.find(([id]) => id === settings?.searchEngine)?.[1] ||
    "Google"
  );
}
export function shortcutFor(id: string, settings: Settings): Shortcut | null {
  if (Object.hasOwn(settings.shortcuts, id)) return settings.shortcuts[id]!;
  const value = SHORTCUTS.find((s) => s.id === id)?.value ?? null;
  if (id === "readAloud" && Object.values(settings.shortcuts).some((binding) => sameShortcut(binding, value))) return null;
  return value;
}
export function shortcutText(value: Shortcut | null): string {
  if (!value) return "未设置";
  const names: Record<number, string> = {
    9: "Tab",
    32: "Space",
    33: "PageUp",
    34: "PageDown",
    35: "End",
    36: "Home",
    37: "←",
    38: "↑",
    39: "→",
    40: "↓",
    188: ",",
    190: ".",
    191: "/",
    192: "`",
    219: "[",
    220: "\\",
    221: "]",
    186: ";",
    187: "=",
    189: "-",
    222: "'",
  };
  const key =
    names[value.key] ||
    (value.key >= 112 && value.key <= 123
      ? `F${value.key - 111}`
      : String.fromCharCode(value.key));
  return [value.ctrl && "Ctrl", value.alt && "Alt", value.shift && "Shift", key]
    .filter(Boolean)
    .join(" + ");
}
export function shortcutFromEvent(e: KeyboardEvent): Shortcut | undefined {
  let key = /^(Key[A-Z]|Digit\d)$/.test(e.code)
    ? e.code.charCodeAt(e.code.length - 1)
    : 0;
  const keys: Record<string, number> = {
    Tab: 9,
    Space: 32,
    PageUp: 33,
    PageDown: 34,
    End: 35,
    Home: 36,
    ArrowLeft: 37,
    ArrowUp: 38,
    ArrowRight: 39,
    ArrowDown: 40,
    Comma: 188,
    Period: 190,
    Slash: 191,
    Backquote: 192,
    BracketLeft: 219,
    Backslash: 220,
    BracketRight: 221,
    Semicolon: 186,
    Equal: 187,
    Minus: 189,
    Quote: 222,
  };
  key ||=
    keys[e.code] ||
    (/^F([1-9]|1[0-2])$/.test(e.code) ? 111 + Number(e.code.slice(1)) : 0);
  if (
    !key ||
    e.metaKey ||
    (!e.ctrlKey && !e.altKey && !(key >= 112 && key <= 123)) ||
    e.isComposing ||
    e.getModifierState?.("AltGraph")
  )
    return;
  return { key, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey };
}
export function sameShortcut(
  a: Shortcut | null | undefined,
  b: Shortcut | null | undefined,
): boolean {
  return (
    !!a &&
    !!b &&
    a.key === b.key &&
    a.ctrl === b.ctrl &&
    a.alt === b.alt &&
    a.shift === b.shift
  );
}
export function validateShortcuts(settings: Settings) {
  const used: Shortcut[] = [];
  for (const item of SHORTCUTS) {
    const value = shortcutFor(item.id, settings);
    if (!value) continue;
    // Downloads, zoom and Reader reload are handled before user bindings.
    const builtInReserved = (item.id === "copyScreenshot" || item.id === "swapSplit") && !value.alt && (
      value.ctrl ? [74, 187, 189].includes(value.key) || (!value.shift && value.key === 48)
        : !value.shift && value.key === 116
    );
    if (
      !shortcutFromValue(value) ||
      (value.ctrl && !value.alt && value.key >= 49 && value.key <= 57) ||
      (value.alt && value.key === 115) ||
      builtInReserved ||
      used.some((other) => sameShortcut(value, other))
    )
      throw Error("快捷键重复或被系统／工作区保留");
    used.push(value);
  }
}
function shortcutFromValue(v: Shortcut): boolean {
  return (
    Number.isInteger(v.key) &&
    ((v.key >= 65 && v.key <= 90) ||
      (v.key >= 48 && v.key <= 57) ||
      (v.key >= 112 && v.key <= 123) ||
      [
        9, 32, 33, 34, 35, 36, 37, 38, 39, 40, 186, 187, 188, 189, 190, 191,
        192, 219, 220, 221, 222,
      ].includes(v.key)) &&
    (v.ctrl || v.alt || (v.key >= 112 && v.key <= 123))
  );
}
