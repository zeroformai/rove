<script setup lang="ts">
// Zigzag SettingsView/FormGroup/FormRow port, Copyright 2026 Zigao Wang,
// Apache-2.0. AppKit controls adapted to accessible Vue controls.
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import PasswordImport from "./PasswordImport.vue";
import roveIcon from "../../../native/assets/icon.png";
import googleIcon from "../../assets/onboarding/google.png";
import bingIcon from "../../assets/onboarding/bing.svg";
import duckDuckGoIcon from "../../assets/onboarding/duckDuckGo.png";
import { useBrowser } from "../../stores/browser";
import { INTERFACE_LANGUAGES } from "../../lib/language";
import { CODEX_ALLOW_ALL, CODEX_SITE_LISTS } from "../../lib/codex-access";
import {
  BROWSING_DATA_OPTIONS,
  SETTINGS_PANES,
  MOTION_SETTINGS_PATH,
  isMotionSettings,
  PAGE_ZOOM_STEPS,
  READ_ALOUD_RATES,
  SEARCH_ENGINES,
  SHORTCUTS,
  SIDEBAR_DENSITIES,
  TRACKING_PROTECTION_LEVELS,
  WEBSITE_LANGUAGES,
  settingsPane,
  settingsFor,
  settingsPermission,
  shortcutFor,
  shortcutText,
  shortcutFromEvent,
  validateShortcuts,
  validSearchTemplate,
  type BrowsingDataKind,
  type SettingsPane,
  type SettingsPath,
  type Settings,
} from "../../lib/settings";
import type { Space } from "../../lib/types";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";
import SearchHighlight from "../common/SearchHighlight.vue";
import { matchesSettingsSearch, settingsSearchWords } from "../../lib/settings-search";
import SpaceIdentityEditor from "./SpaceIdentityEditor.vue";
import SpaceLookEditor from "./SpaceLookEditor.vue";
import { commandLook, committed, frameOf, lookOf, openDraft, type LookFields } from "../../lib/space-look";
import { animationGroups, animationIds, type AnimationId } from "../../lib/animations";
import { paneDirection } from "../../lib/page-motion";
import { useTabLayoutTransition } from "../../lib/tab-layout-transition";
import { permissionBehavior, permissions, sitePermissionOrder, type PermissionKind } from "../../lib/permissions";
import SettingsAbout from "./SettingsAbout.vue";
import SettingsAiAgent from "./SettingsAiAgent.vue";
import SettingsExtensions from "./SettingsExtensions.vue";
import SettingsSitePermissions from "./SettingsSitePermissions.vue";
const props = defineProps<{ tabId: string; url: string }>();
const b = useBrowser(),
  query = ref(""),
  scroll = ref<HTMLElement>(),
  recording = ref("");
const notice = ref(""),
  custom = ref(b.settings.customSearchTemplate),
  folder = ref(b.settings.downloadFolder);
let focusCustomSearch = false;
const editing = ref<string>(),
  spaceName = ref(""),
  spaceIcon = ref<string>(),
  spaceLook = ref<LookFields>({ color: "sky" });
const pending = ref<{
  kind: "space" | "update" | "data";
  id?: string;
  title: string;
  detail: string;
}>();
const clearKinds = ref<BrowsingDataKind[]>([]);
const clearLabels = Object.fromEntries(BROWSING_DATA_OPTIONS) as Record<BrowsingDataKind, string>;
const modal = ref<HTMLElement>();
let previousFocus: HTMLElement | null = null;
watch(
  () => !!editing.value || !!pending.value,
  async (open) => {
    if (open) {
      previousFocus = document.activeElement as HTMLElement;
      await nextTick();
      modal.value?.querySelector<HTMLElement>("input,button")?.focus();
    } else {
      await nextTick();
      previousFocus?.focus();
    }
  },
);
function trapFocus(event: KeyboardEvent) {
  const items = modal.value?.querySelectorAll<HTMLElement>(
    'button:not(:disabled), input, select, [tabindex="0"]',
  );
  if (!items?.length) return;
  const first = items[0]!,
    last = items[items.length - 1]!;
  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}
const navigationIds = [
  ["general", "appearance", "spaces", "shortcuts"],
  ["privacy", "ai-agent", "passwords", "languages", "accessibility", "about"],
  ["extensions"],
  ["experimental"],
] as const satisfies readonly (readonly SettingsPane[])[];
const windowsPanes = new Set<SettingsPane>(["ai-agent", "passwords", "extensions", "accessibility"]);
const navigationGroups = navigationIds.map((ids) =>
  ids.filter((id) => !b.linux || !windowsPanes.has(id))
    .map((id) => SETTINGS_PANES.find((item) => item.id === id)!),
).filter((items) => items.length);
const navigationOrder = navigationGroups.flat().flatMap(({ id }): SettingsPath[] =>
  id === "appearance" ? [id, MOTION_SETTINGS_PATH] : [id],
);
const engineIcons: Partial<Record<Settings["searchEngine"], string>> = {
  google: googleIcon,
  bing: bingIcon,
  duckDuckGo: duckDuckGoIcon,
};
const pane = computed(() => {
  const id = settingsPane(props.url);
  return b.linux && windowsPanes.has(id) ? "general" : id;
});
const motionPage = computed(() => isMotionSettings(props.url));
const pagePath = computed(() => motionPage.value ? MOTION_SETTINGS_PATH : pane.value);
const motionTitle = computed(() => b.t("动态效果设置"));
const motionSummary = computed(() => b.t("按功能单独开关动画，或减少整个界面的动态效果。"));
const motionHeading = ref<HTMLElement>();
const motionLink = ref<HTMLButtonElement>();
let motionBack = false;
function closeMotion() {
  motionBack = true;
  pick("appearance");
}
watch(motionPage, async (open) => {
  const back = motionBack;
  motionBack = false;
  await nextTick();
  if (open) motionHeading.value?.focus();
  else if (back) motionLink.value?.focus();
});
const paneMeta = computed(() => SETTINGS_PANES.find((item) => item.id === pane.value)!);
const paneDir = ref<0 | 1 | -1>(0);
let focusSuggestions = false;
watch(pagePath, (next, prev) => {
  paneDir.value = paneDirection(
    navigationOrder,
    prev,
    next,
  );
  scroll.value?.scrollTo({ top: 0, behavior: "instant" });
  if (focusSuggestions && next === "general") focusSearchSuggestions();
});
function focusSearchSuggestions() {
  focusSuggestions = false;
  nextTick(() => document.getElementById(`setting-suggestions-${props.tabId}`)?.focus());
}
const searching = computed(() => !!query.value.trim());
const words = computed(() => settingsSearchWords(query.value));
function matches(...text: string[]) {
  return matchesSettingsSearch(words.value, ...text);
}
const showMotionLink = computed(() => searching.value
  ? matches(motionTitle.value, motionSummary.value, "motion settings animation 动画 動畫")
  : pane.value === "appearance" && !motionPage.value);
const permissionDetail = computed(() => b.linux ? undefined : settingsPermission(props.url));
const morePermissions = ref(false);
const permissionSiteFilter = ref("");
let permissionBack = false;
const visiblePermissions = computed(() => {
  if (b.linux) return [];
  if (!searching.value) return pane.value === "privacy" ? sitePermissionOrder : [];
  if (matches(b.t("隐私"), b.t("网站权限"), b.t("网站权限默认行为"), "privacy site permissions default")) {
    return sitePermissionOrder;
  }
  return sitePermissionOrder.filter((kind) =>
    matches(b.t(permissions[kind].name), b.t(permissionBehavior[kind].ask), b.t(permissionBehavior[kind].block), kind) ||
    (kind === "screen" && matches(b.t("更多权限"), "more permissions")) ||
    b.permissionRules.some(([scope]) => scope.kind === kind &&
      matches(b.t(permissions[kind].name), b.t("网站权限"), scope.page, scope.requester)),
  );
});
function openPermission(kind: PermissionKind) {
  if (kind === "screen") morePermissions.value = true;
  permissionSiteFilter.value = searching.value && b.permissionRules.some(([scope]) =>
    scope.kind === kind && matches(scope.page, scope.requester),
  ) ? query.value.trim() : "";
  query.value = "";
  b.send({ type: "settingsPane", id: props.tabId, pane: `privacy/permissions/${kind}` });
}
function closePermission() {
  permissionBack = true;
  pick("privacy");
}
watch(permissionDetail, async (kind, previous) => {
  const back = permissionBack;
  permissionBack = false;
  await nextTick();
  if (kind) document.getElementById(`permission-heading-${props.tabId}`)?.focus();
  else if (back && previous) document.getElementById(`permission-${previous}-${props.tabId}`)?.focus();
});
type Row = {
  id: string;
  title: string;
  detail: string;
  kind: "toggle" | "select" | "input" | "button" | "status";
  animation?: AnimationId;
  forcedOn?: boolean;
  options?: readonly (readonly [string | number, string])[];
  action?: string;
  keywords?: string;
} & (
  | { setting: keyof Settings; requiresRestart: true; restartHint?: string }
  | { setting?: keyof Settings; requiresRestart?: false; restartHint?: never }
);
type Group = { pane: SettingsPane; motion?: true; sidebarOnly?: true; title: string; rows: Row[] };
const devtoolsMcpFromEnv = window.__ERA_DEVTOOLS_MCP_FROM_ENV__ === true;
const startupSettings = settingsFor(window.__ERA_INITIAL_STATE__?.settings);
const groups = computed<Group[]>(() => [
  {
    pane: "general",
    title: b.t("搜索"),
    rows: [
      {
        id: "engine",
        title: b.t("搜索引擎"),
        detail: b.t("输入的内容不是网址时，使用此引擎搜索。"),
        kind: "select",
        setting: "searchEngine",
        options: SEARCH_ENGINES.map(([id, name]) => [id, b.t(name)]),
        keywords: "search engine",
      },
      ...(b.settings.searchEngine === "custom"
        ? [
            {
              id: "custom",
              title: b.t("搜索地址"),
              detail:
                b.t("用 %s 表示搜索词，例如 https://example.com/search?q=%s。"),
              kind: "input" as const,
              setting: "customSearchTemplate" as const,
            },
          ]
        : []),
      {
        id: "suggestions",
        title: b.t("搜索建议"),
        detail:
          b.settings.searchEngine === "google"
            ? b.t("输入的搜索词会发送给 Google 获取建议。")
            : b.t("当前引擎不提供远程建议；输入的搜索词仅在搜索时发送。"),
        kind: "toggle",
        setting: "searchSuggestions",
        keywords: "suggestions",
      },
    ],
  },
  {
    pane: "general",
    title: b.t("窗口"),
    rows: [
      {
        id: "default",
        title: b.t("默认浏览器"),
        detail: !b.native ? b.t("请在 Rove 桌面版中设置默认浏览器。") : !b.defaultBrowser ? b.t("在 Windows 设置中选择 Rove 打开网页链接。") : b.defaultBrowser.http && b.defaultBrowser.https ? b.t("Rove 已是 HTTP 和 HTTPS 链接的默认浏览器。") : b.defaultBrowser.http || b.defaultBrowser.https ? b.t("部分网页链接仍由其他浏览器打开，请在 Windows 中将 HTTP 和 HTTPS 都设为 Rove。") : b.t("Rove 尚未设为默认浏览器。在 Windows 设置中选择 Rove。"),
        kind: "button",
        action: b.t("设为默认浏览器"),
        keywords: "default browser",
      },
      {
        id: "quit",
        title: b.t("退出前询问"),
        detail: b.t("关闭窗口前确认，避免意外关闭所有标签页。"),
        kind: "toggle",
        setting: "askBeforeQuit",
        keywords: "ask before quitting",
      },
    ],
  },
  {
    pane: "appearance",
    title: b.t("主题"),
    rows: [
      {
        id: "theme",
        title: b.t("外观"),
        detail: b.t("选择浏览器界面的浅色或深色外观。"),
        kind: "select",
        options: [
          ["light", b.t("浅色")],
          ["dark", b.t("深色")],
        ],
        keywords: "theme appearance 深色模式 浅色模式",
      },
    ],
  },
  {
    pane: "appearance",
    title: b.t("标签页"),
    rows: [
      {
        id: "horizontal-tabs",
        title: b.t("水平标签页"),
        detail: b.t("将标签页移到窗口顶部，隐藏侧边栏和资料库。"),
        kind: "toggle",
        setting: "horizontalTabs",
        keywords: "horizontal vertical tabs top 竖直 垂直 横向 标签栏",
      },
    ],
  },
  {
    pane: "appearance",
    sidebarOnly: true,
    title: b.t("侧边栏设置"),
    rows: [
      {
        id: "sidebar-right",
        title: b.t("侧边栏右置"),
        detail: b.t("将侧边栏移到窗口右侧。"),
        kind: "toggle",
        setting: "sidebarRight",
        keywords: "sidebar position left right 侧栏 位置 左侧 右侧",
      },
      {
        id: "sidebar-density",
        title: b.t("侧边栏紧凑程度"),
        detail: b.t("调整侧边栏元素之间的间距和标签按钮的内边距。"),
        kind: "select",
        setting: "sidebarDensity",
        options: SIDEBAR_DENSITIES.map(([id, label]) => [id, b.t(label)]),
        keywords: "sidebar density spacing padding compact comfortable 侧栏 紧凑程度",
      },
      {
        id: "names",
        title: b.t("大号工作区名称"),
        detail: b.t("在侧栏上方以轻盈的大字号显示名称；关闭后使用普通标题。"),
        kind: "toggle",
        setting: "largeSpaceNames",
        keywords: "large space names",
      },
      {
        id: "favorites",
        title: b.t("每行常用网站"),
        detail: b.t("自动根据侧栏宽度调整；也可固定每行的数量。"),
        kind: "select",
        setting: "favoritesPerRow",
        options: [
          [0, b.t("自动")],
          [2, "2"],
          [3, "3"],
          [4, "4"],
        ],
        keywords: "favorites per row",
      },
    ],
  },
  {
    pane: "accessibility",
    title: b.t("网页缩放"),
    rows: [
      {
        id: "page-zoom",
        title: b.t("默认页面缩放"),
        detail: b.t("未单独设置缩放的网页会使用此比例。"),
        kind: "select",
        setting: "defaultPageZoom",
        options: PAGE_ZOOM_STEPS.map((factor) => [factor, `${Math.round(factor * 100)}%`]),
        keywords: "default page zoom 网页缩放 頁面縮放 網頁縮放",
      },
    ],
  },
  {
    pane: "accessibility",
    title: b.t("语音"),
    rows: [
      {
        id: "read-aloud-enabled",
        title: b.t("文本朗读"),
        detail: b.t("打开后可用快捷键朗读网页，或右键朗读所选文本。"),
        kind: "toggle",
        setting: "readAloudEnabled",
        keywords: "read aloud text to speech tts 朗讀",
      },
      {
        id: "read-aloud-rate",
        title: b.t("朗读语速"),
        detail: b.t("语速在下次开始朗读时生效。"),
        kind: "select",
        setting: "readAloudRate",
        options: READ_ALOUD_RATES.map(([rate, label]) => [rate, b.t(label)]),
        keywords: "read aloud text to speech tts narration speech rate 朗讀 語速",
      },
    ],
  },
  {
    pane: "appearance",
    motion: true,
    title: b.t("动态效果"),
    rows: [
      {
        id: "sidebar-resize-animation",
        title: b.t("动画"),
        detail: b.t("标准模式默认关闭标签页切换、拖动标签倾斜和侧栏缩放预览，完整模式默认开启。单独设置的选项优先。"),
        kind: "select",
        setting: "sidebarResizeAnimation",
        options: [["standard", b.t("标准")], ["full", b.t("完整")]],
        keywords: "animation sidebar resize 侧栏 拖动 回弹 完整",
      },
      {
        id: "motion",
        title: b.t("减少动态效果"),
        detail: b.t("使用原地淡入淡出，减少滑动和缩放；同时遵循系统设置。"),
        kind: "toggle",
        setting: "reduceMotion",
        keywords: "reduce motion animation 动画",
      },
    ],
  },
  ...animationGroups.map(([title, items]): Group => ({
    pane: "appearance",
    motion: true,
    title: b.t(title),
    rows: items.map(([animation, label]): Row => ({
      id: "animation-" + animation,
      animation,
      title: b.t(label),
      detail: "",
      kind: "toggle",
      keywords: "动画 動畫 动态效果 animation motion " + animation,
    })),
  })),
  {
    pane: "general",
    title: b.t("标签页"),
    rows: [
      {
        id: "new-tab-position",
        title: b.t("新标签位置"),
        detail: b.t("选择新标签出现在列表底部，还是当前标签下方。当前标签已固定时，新标签会放在普通标签区顶部。"),
        kind: "select",
        setting: "newTabPosition",
        options: [["bottom", b.t("列表底部")], ["afterCurrent", b.t("当前标签下方")]],
        keywords: "new tab position placement tabs 新增分頁",
      },
      {
        id: "sleep",
        title: b.t("后台标签休眠"),
        detail:
          b.t("一段时间没有查看的标签页会释放内存，再次打开时回到原来的位置；正在播放声音或加载中的标签页不会休眠。"),
        kind: "toggle",
        setting: "sleepTabs",
        keywords: "tabs sleep asleep memory background suspend 标签 休眠 内存",
      },
    ],
  },
  {
    pane: "general",
    title: b.t("下载"),
    rows: [
      {
        id: "folder",
        title: b.t("保存下载到"),
        detail: b.t("填写已存在的文件夹完整路径；留空使用系统下载文件夹。"),
        kind: "input",
        setting: "downloadFolder",
        keywords: "downloads folder",
      },
    ],
  },
  {
    pane: "general",
    title: b.t("欢迎引导"),
    rows: [
      {
        id: "onboarding",
        title: b.t("重新选择常用网站，或了解首次使用流程。"),
        detail: "",
        kind: "button",
        action: b.t("打开"),
        keywords: "onboarding welcome guide 欢迎引导 欢迎向导",
      },
    ],
  },
  {
    pane: "passwords",
    title: b.t("迁移密码"),
    rows: [
      {
        id: "password-import",
        title: b.t("从其他浏览器导入密码"),
        detail: "",
        kind: "button",
        action: b.t("导入密码文件…"),
        keywords: "Edge Chrome Firefox CSV password import 迁移 密碼匯入",
      },
    ],
  },
  {
    pane: "passwords",
    title: b.t("自动填充"),
    rows: [
      {
        id: "passwords",
        title: b.t("提示保存密码"),
        detail: b.t("由 WebView2 管理网站密码的保存提示。"),
        kind: "toggle",
        setting: "savePasswords",
        keywords: "save passwords",
      },
      {
        id: "autofill",
        title: b.t("自动填充表单"),
        detail: b.t("允许填充表单信息，并在登录页提供已导入密码的账号选择。"),
        kind: "toggle",
        setting: "autofill",
        keywords: "forms autofill",
      },
    ],
  },
  {
    pane: "privacy",
    title: b.t("网络连接"),
    rows: [
      {
        id: "tracking-protection",
        title: b.t("跟踪防护"),
        detail: b.t("限制跨站跟踪。更改后请刷新网页，严格模式可能影响部分网站。"),
        kind: "select",
        setting: "trackingProtection",
        options: TRACKING_PROTECTION_LEVELS.map(([id, label]) => [id, b.t(label)]),
        keywords: "tracking prevention tracker 防追踪 防跟踪",
      },
      {
        id: "font-fingerprint-protection",
        title: b.t("字体指纹保护"),
        detail: b.t("阻止网站读取本机字体列表，并限制网页脚本通过本地字体源探测已安装的字体。"),
        kind: "toggle",
        setting: "fontFingerprintProtection",
        requiresRestart: true,
        keywords: "font fingerprint protection local fonts 字體指紋 字型",
      },
      {
        id: "secure-dns",
        title: b.t("安全 DNS"),
        detail: b.t("当前 DNS 服务支持时，通过 HTTPS 加密网页的 DNS 查询。无法使用或关闭时，使用系统 DNS。"),
        kind: "toggle",
        setting: "secureDns",
        requiresRestart: true,
        restartHint: window.__ERA_SECURE_DNS_PREFERENCE_FAILED__
          ? b.t("安全 DNS 设置未能应用，请重启 Rove 后重试。") : undefined,
        keywords: "secure DNS DNS over HTTPS DoH 加密 域名解析 網域名稱解析",
      },
      {
        id: "webRtcAddressProtection",
        title: b.t("WebRTC 地址保护"),
        detail: b.t("限制 WebRTC 使用未经过代理的 UDP 连接，减少 IP 地址暴露。部分音视频通话可能受影响。"),
        kind: "toggle",
        setting: "webRtcAddressProtection",
        requiresRestart: true,
        restartHint: window.__ERA_WEB_RTC_PREFERENCE_FAILED__
          ? b.t("无法应用 WebRTC 地址保护设置，请重启 Rove 后重试。") : undefined,
        keywords: "webrtc ip address protection proxy vpn udp 代理",
      },
      {
        id: "search-privacy",
        title: b.t("搜索时发送的输入"),
        detail: b.t("使用 Google 并开启搜索建议时，提交搜索前输入的内容可能会发送给 Google。"),
        kind: "button",
        action: b.t("转到搜索建议"),
        keywords: "search suggestions Google remote privacy",
      },
    ],
  },
  {
    pane: "privacy",
    title: b.t("浏览数据"),
    rows: [
      {
        id: "remember",
        title: b.t("记录浏览历史"),
        detail:
          b.t("关闭后将停止写入 Rove 的访问历史。已有历史会保留，打开的和最近关闭的标签页仍会随会话保存。"),
        kind: "toggle",
        setting: "rememberHistory",
        keywords: "remember browsing history",
      },
      {
        id: "clear-data",
        title: b.t("清除浏览数据"),
        detail: b.t("选择要清除的浏览历史、缓存的图片和文件、Cookie 和网站数据或下载记录。"),
        kind: "button",
        action: b.t("清除…"),
        keywords: "clear history cache cookies site data storage downloads",
      },
    ],
  },
  {
    pane: "languages",
    title: b.t("首选语言"),
    rows: [
      {
        id: "language",
        title: b.t("界面语言"),
        detail: b.t("用于显示 Rove 的菜单、设置和提示。"),
        kind: "select",
        setting: "language",
        options: INTERFACE_LANGUAGES,
        keywords: "language locale 界面语言 简体中文 繁體中文 介面語言 English",
      },
      {
        id: "website-language",
        title: b.t("网站使用的语言"),
        detail: b.t("向网站发送首选语言。网站可自行决定显示语言。"),
        kind: "select",
        setting: "websiteLanguage",
        requiresRestart: true,
        options: WEBSITE_LANGUAGES.map(([id, label]) => [id, id ? label : b.t(label)] as const),
        keywords: "website language accept-language 网页语言 網站語言",
      },
    ],
  },
  {
    pane: "languages",
    title: b.t("拼写检查"),
    rows: [
      {
        id: "spell-check",
        title: b.t("在网页中检查拼写"),
        detail: b.t("由 Windows 和 WebView2 管理，取决于输入语言与网站设置。"),
        kind: "status",
        action: b.t("跟随系统"),
        keywords: "spell check spelling 拼字 拼寫",
      },
    ],
  },
  {
    pane: "languages",
    title: b.t("网页翻译"),
    rows: [
      {
        id: "translation",
        title: b.t("翻译网页"),
        detail: b.t("Rove 尚未接入网页翻译服务。"),
        kind: "status",
        action: b.t("暂未提供"),
        keywords: "translation translate 翻译 翻譯",
      },
    ],
  },
  {
    pane: "experimental",
    title: b.t("下载"),
    rows: [
      {
        id: "organize-downloads",
        title: b.t("下载自动归类"),
        detail: b.t("按扩展名将图片、文档、压缩包、音频和视频保存到下载目录的子文件夹。其他文件及手动选择的保存位置不受影响。"),
        kind: "toggle",
        setting: "organizeDownloads",
        keywords: "download organize categories sort 文件类型 自動歸類",
      },
    ],
  },
  {
    pane: "spaces",
    title: b.t("触控板手势"),
    rows: [
      {
        id: "one-space-per-swipe",
        title: b.t("每次滑动只切换一个工作区"),
        detail: b.t("在侧栏左右滑动切换工作区后，抬手再滑才能继续切换。"),
        kind: "toggle",
        setting: "oneSpacePerSwipe",
        keywords: "touchpad trackpad gesture swipe space 触摸板 手势 单次 滑动",
      },
    ],
  },
  {
    pane: "experimental",
    title: b.t("工作区"),
    rows: [
      {
        id: "workspace-number-hints",
        title: b.t("工作区数字提示"),
        detail: b.t("按住 Ctrl 时，在侧栏显示工作区编号。关闭提示不影响 Ctrl + 1–9 切换工作区。"),
        kind: "toggle",
        setting: "workspaceNumberHints",
        keywords: "Ctrl workspace number hints shortcut 工作區 數字 提示",
      },
    ],
  },
  {
    pane: "experimental",
    title: b.t("网页调试"),
    rows: [
      {
        id: "devtoolsMcp",
        title: "Chrome DevTools MCP",
        detail: b.t("允许本机 MCP 客户端通过无需身份验证的端口访问和调试网页。") + " " +
          b.t("启用后，部分网站的人机验证可能失败。"),
        kind: "toggle",
        setting: "devtoolsMcp",
        requiresRestart: true,
        restartHint: devtoolsMcpFromEnv
          ? b.t("此接口由 ROVE_DEVTOOLS_MCP 启用。清除该变量并重启 Rove 后可在此更改。") : undefined,
        forcedOn: devtoolsMcpFromEnv,
        keywords: "cdp devtools remote debugging 开发者工具 開發人員工具",
      },
    ],
  },
]);
const restartRequired = computed(() => b.nativePopup && groups.value.some(group =>
  group.rows.some(row => row.requiresRestart && !row.forcedOn && b.settings[row.setting] !== startupSettings[row.setting]),
));
function withRestartHint(row: Row): Row {
  if (!row.requiresRestart) return row;
  const hint = row.restartHint ?? b.t("更改后重启 Rove 生效。");
  return { ...row, detail: `${row.detail} ${hint}` };
}
const windowsRows = new Set([
  "animation-extensions", "animation-extensionPage", "animation-extensionProgress", "animation-extensionDialog",
  "animation-sidebarBlur", "animation-splitSwap", "animation-sidebarResize", "animation-tabPreview", "animation-tabSnapshot", "animation-screenshot",
  "animation-splitEnter", "animation-splitExit", "animation-splitResize", "animation-reader",
  "animation-readerReveal", "animation-readerImages", "animation-readerStyle", "animation-readerOptions", "animation-readerChoice",
  "default", "sleep", "tracking-protection", "font-fingerprint-protection",
  "secure-dns", "webRtcAddressProtection", "devtoolsMcp", "suggestions", "search-privacy", "website-language", "spell-check",
]);
const visibleGroups = computed(() =>
  groups.value.flatMap((group) => {
    if (b.settings.horizontalTabs && group.sidebarOnly) return [];
    if (b.linux && windowsPanes.has(group.pane)) return [];
    if (!searching.value && (group.pane !== pane.value || !!group.motion !== motionPage.value)) return [];
    const meta = SETTINGS_PANES.find((p) => p.id === group.pane)!;
    const rows = group.rows.map(withRestartHint).filter(
      (row) =>
        (!b.linux || !windowsRows.has(row.id)) && (
          !searching.value ||
          matches(b.t(meta.title), meta.keywords, group.title) ||
          matches(row.title, row.detail, row.keywords || "", row.action || "")
        ),
    );
    return rows.length ? [{ ...group, rows, key: group.rows[0]!.id }] : [];
  }),
);
function countBySpace(items: { spaceId?: string }[]) {
  const counts = new Map<string, number>();
  for (const { spaceId } of items) {
    if (spaceId) counts.set(spaceId, (counts.get(spaceId) ?? 0) + 1);
  }
  return counts;
}
const tabCounts = computed(() => countBySpace(b.state.tabs.filter(tab => !tab.pinned)));
const pinCounts = computed(() => countBySpace(b.state.pins ?? []));
const visibleSpaces = computed(() =>
  b.state.spaces.filter(
    (space) => !searching.value || matches(b.t("工作区"), b.t("你的工作区"), "spaces", space.name),
  ),
);
const visibleShortcuts = computed(() =>
  SHORTCUTS.filter(({ id }) => !b.linux || !["reader", "readAloud", "copyScreenshot"].includes(id)).map((item) => ({
    id: item.id,
    title: b.t(item.title),
    group: b.t(item.group),
    keys: b.t(shortcutText(shortcutFor(item.id, b.settings))),
  })).filter(
    (item) =>
      !searching.value ||
      matches(
        b.t("快捷键"),
        item.group,
        item.title,
        item.keys,
      ),
  ),
);
const showSpaces = computed(
  () =>
    (searching.value || pane.value === "spaces") &&
    !!visibleSpaces.value.length,
);
const showShortcuts = computed(
  () =>
    (searching.value || pane.value === "shortcuts") &&
    !!visibleShortcuts.value.length,
);
const aboutPane = SETTINGS_PANES.find((item) => item.id === "about")!;
const aboutSummary = computed(() => b.t("当前版本、软件更新、更新通道和更新来源。"));
const showAboutResult = computed(() =>
  searching.value && matches(b.t(aboutPane.title), aboutSummary.value, aboutPane.keywords),
);
const extensionSummary = computed(() => b.t("加载本地 Chrome 扩展或从 Chrome 网上应用店安装。"));
const showExtensionsResult = computed(() =>
  !b.linux && searching.value && matches(b.t("扩展"), extensionSummary.value, "extension plugin 插件 Manifest V3"),
);
const aiAgentPane = SETTINGS_PANES.find((item) => item.id === "ai-agent")!;
const codexSummary = computed(() => [CODEX_ALLOW_ALL, ...CODEX_SITE_LISTS.map(([, title]) => title)]
  .map((label) => b.t(label)).join(b.settings.language === "en" ? ", " : "、"));
const showAiAgentResult = computed(() => !b.linux && searching.value && matches(
  b.t(aiAgentPane.title), b.t("网站访问"), aiAgentPane.keywords, codexSummary.value,
));
const noResults = computed(
  () =>
    searching.value &&
    !visibleGroups.value.length &&
    !visiblePermissions.value.length &&
    !showSpaces.value &&
    !showShortcuts.value &&
    !showMotionLink.value &&
    !showAboutResult.value &&
    !showExtensionsResult.value &&
    !showAiAgentResult.value,
);
function pick(id: SettingsPath) {
  query.value = "";
  recording.value = "";
  b.send({ type: "settingsPane", id: props.tabId, pane: id });
}
function update(key: keyof Settings, value: unknown) {
  notice.value = "";
  b.send({ type: "settingsUpdate", settings: { ...b.settings, [key]: value } });
}
const switchLayout = useTabLayoutTransition(b, () => update("horizontalTabs", !b.settings.horizontalTabs));
function jumpToMotionGroup(event: Event) {
  const select = event.target as HTMLSelectElement;
  const group = scroll.value?.querySelector<HTMLElement>(`[data-motion-group="${select.value}"]`);
  select.value = "";
  group?.scrollIntoView({ block: "start" });
  group?.querySelector("h3")?.focus({ preventScroll: true });
}
function setAnimations(enabled?: boolean) {
  update("animationOverrides", enabled === undefined ? {} : Object.fromEntries(animationIds.map(id => [id, enabled])));
}
function toggle(row: Row) {
  if (row.animation) {
    update("animationOverrides", { ...b.settings.animationOverrides, [row.animation]: !b.animationOn(row.animation) });
  } else if (row.setting === "horizontalTabs") {
    switchLayout();
  } else if (row.setting) update(row.setting, !value(row));
}
function value(row: Row) {
  if (row.animation) return b.animationOn(row.animation);
  if (row.forcedOn) return true;
  return row.id === "theme"
    ? b.state.theme
    : row.setting
      ? b.settings[row.setting]
      : "";
}
function select(row: Row, event: Event) {
  const selected = (event.target as HTMLSelectElement).value;
  if (row.id === "theme") {
    if (selected !== b.state.theme) b.send({ type: "theme" });
  } else if (row.setting) {
    const option = row.options?.find(([value]) => String(value) === selected);
    if (row.id === "engine") focusCustomSearch = selected === "custom" && !custom.value;
    if (option) update(row.setting, option[0]);
  }
}
function saveInput(id: string) {
  if (id === "custom") {
    if (custom.value && !validSearchTemplate(custom.value.trim())) {
      notice.value = b.t("搜索地址需要包含 %s，并使用有效的 HTTP 或 HTTPS 网址。");
      return;
    }
    update("customSearchTemplate", custom.value.trim());
  } else update("downloadFolder", folder.value.trim());
}
function action(row: Row) {
  if (row.id === "onboarding") {
    b.openOnboarding();
    return;
  }
  if (row.id === "default") {
    if (!b.native) { notice.value = b.t("请在 Rove 桌面版中设置默认浏览器。"); return; }
    b.send({ type: "systemSettings" });
    return;
  }
  if (row.id === "search-privacy") {
    focusSuggestions = true;
    pick("general");
    if (pane.value === "general") focusSearchSuggestions();
  } else if (row.id === "clear-data") {
    clearKinds.value = [];
    pending.value = { kind: "data", title: b.t("清除浏览数据"), detail: b.t("选择要清除的项目。清理范围为全部时间。") };
  }
}
function editSpace(space?: Space) {
  editing.value = space?.id || "new";
  spaceName.value = space?.name || "";
  spaceIcon.value = space?.icon;
  const source = space ?? { color: "sky" as const };
  spaceLook.value = committed(openDraft(source, b.state.theme === "dark"), lookOf(source));
}
function saveSpace() {
  if (!spaceName.value.trim()) {
    notice.value = b.t("请输入工作区名称。");
    return;
  }
  b.send({
    type: editing.value === "new" ? "spaceCreate" : "spaceUpdate",
    id: editing.value,
    name: spaceName.value.trim(),
    icon: spaceIcon.value ?? null,
    background: true,
    ...commandLook(spaceLook.value),
  });
  editing.value = undefined;
}
function tileStyle(space: Space) {
  const painted = frameOf(space, b.state.theme, false);
  return painted.custom ? { background: painted.end ? `linear-gradient(160deg, ${painted.start}, ${painted.end})` : painted.start } : undefined;
}
function dropSpace(event: DragEvent, before: string) {
  const id = event.dataTransfer?.getData("text/era-space");
  if (id) b.send({ type: "spaceReorder", id, before });
}
function askToUpdate(offerId: string) {
  const { channel, version, phase, offerId: readyId } = b.updateStatus;
  if (phase !== "ready" || offerId !== readyId) return;
  const name = b.t(channel === "canary" ? "Canary 构建 {version}" : "版本 {version}", { version: version ?? "" });
  pending.value = {
    kind: "update",
    id: offerId,
    title: b.t("更新并重启 Rove？"),
    detail: b.t("{name} 已下载并校验。确认后，Rove 会保存浏览会话、安装更新并重新打开。", { name }),
  };
}
watch(
  () => [
    b.updateStatus.phase, b.updateStatus.offerId, pane.value, searching.value,
    b.state.activeTab, editing.value, pending.value?.kind,
  ] as const,
  ([phase, offerId, currentPane, isSearching, activeTab, activeEditor, existingDialog]) => {
    if (pending.value?.kind === "update" && (phase !== "ready" || pending.value.id !== offerId))
      pending.value = undefined;
    if (phase === "ready" && offerId && currentPane === "about" && !isSearching
        && activeTab === props.tabId && !activeEditor && !existingDialog && b.claimUpdatePrompt(offerId)) {
      askToUpdate(offerId);
    }
  },
  { immediate: true },
);
function confirm() {
  if (!pending.value) return;
  if (pending.value.kind === "space")
    b.send({ type: "spaceDelete", id: pending.value.id });
  else if (pending.value.kind === "update") {
    if (pending.value.id) b.installUpdate(pending.value.id);
  } else if (b.native) {
    b.clearBrowsingData(BROWSING_DATA_OPTIONS.map(([kind]) => kind).filter((kind) => clearKinds.value.includes(kind)));
  } else notice.value = b.t("界面预览不保存真实浏览数据；请在 Windows 应用中清除。");
  pending.value = undefined;
}
function record(event: KeyboardEvent) {
  if (!recording.value) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  if (event.key === "Escape") {
    recording.value = "";
    return;
  }
  const binding =
    event.key === "Backspace" || event.key === "Delete"
      ? null
      : shortcutFromEvent(event);
  if (binding === undefined) return;
  const next = {
    ...b.settings,
    shortcuts: { ...b.settings.shortcuts, [recording.value]: binding },
  };
  try {
    validateShortcuts(next);
    update("shortcuts", next.shortcuts);
    recording.value = "";
  } catch (error) {
    notice.value = String(error).replace(/^Error: /, "");
  }
}
watch(recording, (id) => {
  window.removeEventListener("keydown", record, true);
  if (id) window.addEventListener("keydown", record, true);
});
watch(
  () => props.url,
  () => {
    scroll.value?.scrollTo({ top: 0, behavior: "instant" });
  },
);
watch(query, () => {
  scroll.value?.scrollTo({ top: 0, behavior: "instant" });
});
watch(() => b.settings.searchEngine, (engine) => {
  if (!focusCustomSearch) return;
  focusCustomSearch = false;
  if (engine === "custom") {
    // Wait for the picker to finish restoring focus to the select.
    requestAnimationFrame(() => document.getElementById(`custom-${props.tabId}`)?.focus());
  }
});
watch(
  () => b.settings.customSearchTemplate,
  (v) => (custom.value = v),
);
watch(
  () => b.settings.downloadFolder,
  (v) => (folder.value = v),
);
onBeforeUnmount(() => window.removeEventListener("keydown", record, true));
</script>
<template>
  <section class="settings-page" :aria-label="b.t('设置')">
    <div class="settings-layout" :inert="!!editing || !!pending">
      <aside class="settings-navigation">
        <div class="settings-brand">
          <img :src="roveIcon" alt="" width="24" height="24" draggable="false" />
          <h1>{{ b.t('设置') }}</h1>
        </div>
        <nav :aria-label="b.t('设置分类')">
          <ul v-for="items in navigationGroups" :key="items[0]!.id" class="settings-nav-group">
            <li v-for="item in items" :key="item.id">
              <button
                :aria-label="b.t(item.title)"
                :aria-current="pane === item.id && !searching ? 'page' : undefined"
                @click="pick(item.id)"
              >
                <Icon :name="item.icon" :size="17" /><span>{{ b.t(item.title) }}</span>
              </button>
            </li>
          </ul>
        </nav>
      </aside>
      <div class="settings-main">
        <header class="settings-page-header">
          <div class="settings-header-inner">
            <label class="settings-search">
              <Icon name="search" :size="15" />
              <input
                v-model="query"
                type="search"
                :placeholder="b.t('查找设置')"
                :aria-label="b.t('查找设置')"
                @keydown.esc.stop="query = ''"
              />
            </label>
            <div v-if="restartRequired" class="settings-restart">
              <span role="status">{{ b.t('重启 Rove 以应用设置更改。') }}</span>
              <button type="button" class="primary-button" :disabled="b.updating" @click="b.send({ type: 'restart' })">
                {{ b.t('立即重启') }}
              </button>
            </div>
            <div v-if="motionPage && !searching" class="settings-subpage-heading">
              <button type="button" class="icon-button" :aria-label="b.t('返回外观')" @click="closeMotion">
                <Icon name="back" :size="17" />
              </button>
              <h2 ref="motionHeading" tabindex="-1">{{ motionTitle }}</h2>
              <select class="setting-select" :aria-label="b.t('跳转到分组')" @change="jumpToMotionGroup">
                <option value="" disabled selected>{{ b.t("跳转到分组") }}</option>
                <option v-for="group in visibleGroups" :key="group.key" :value="group.key">{{ group.title }}</option>
              </select>
            </div>
            <h2 v-else>
              <Icon :name="searching ? 'search' : paneMeta.icon" :size="19" />
              {{ searching ? b.t('搜索结果') : b.t(paneMeta.title) }}
            </h2>
          </div>
        </header>
        <div ref="scroll" class="settings-scroll" :data-page-dir="paneDir">
          <Transition name="settings-pane" :css="b.animationOn('settingsPane')">
          <div :key="pagePath" class="settings-content">
            <SettingsSitePermissions v-if="permissionDetail && !searching" :key="permissionDetail" :tab-id="tabId"
              :kind="permissionDetail" :initial-filter="permissionSiteFilter" @back="closePermission" />
            <template v-else>
            <SettingsAbout v-if="pane === 'about' && !searching" :tab-id="tabId" @confirm-update="askToUpdate" />
            <SettingsExtensions v-if="pane === 'extensions' && !searching" />
            <SettingsAiAgent v-if="pane === 'ai-agent' && !searching" :tab-id="tabId" />
            <button v-if="showAiAgentResult" type="button" class="about-search-result" @click="pick('ai-agent')">
              <Icon :name="aiAgentPane.icon" />
              <span class="setting-description">
                <strong><SearchHighlight :text="b.t(aiAgentPane.title)" :words="words" /></strong>
                <span class="about-search-summary"><SearchHighlight :text="codexSummary" :words="words" /></span>
              </span>
              <Icon name="forward" :size="13" />
            </button>
            <button v-if="showExtensionsResult" class="about-search-result" @click="pick('extensions')">
              <Icon name="extension" />
              <span class="setting-description">
                <strong><SearchHighlight :text="b.t('扩展')" :words="words" /></strong>
                <span class="about-search-summary"><SearchHighlight :text="extensionSummary" :words="words" /></span>
              </span>
              <Icon name="forward" :size="13" />
            </button>
            <button v-if="showAboutResult" class="about-search-result" @click="pick('about')">
              <Icon name="info" />
              <span class="setting-description">
                <strong><SearchHighlight :text="b.t(aboutPane.title)" :words="words" /></strong>
                <span class="about-search-summary"><SearchHighlight :text="aboutSummary" :words="words" /></span>
              </span>
              <Icon name="forward" :size="13" />
            </button>
            <button v-if="showMotionLink" ref="motionLink" type="button" class="about-search-result"
              :aria-label="motionTitle" @click="pick(MOTION_SETTINGS_PATH)">
              <Icon name="sun" />
              <span class="setting-description">
                <strong><SearchHighlight :text="motionTitle" :words="words" /></strong>
                <span class="about-search-summary"><SearchHighlight :text="motionSummary" :words="words" /></span>
              </span>
              <Icon name="forward" :size="13" />
            </button>
            <p
              v-if="(pane !== 'about' || searching) && notice"
              class="settings-feedback"
              role="status"
            >
              {{ b.message(notice) }}
            </p>
            <section
              v-for="group in visibleGroups"
              :key="group.key"
              class="settings-group"
              :data-motion-group="group.motion ? group.key : undefined"
              :aria-label="group.title"
            >
              <h3 :tabindex="group.motion ? -1 : undefined" :class="{ 'settings-result-heading': searching }">
                <span v-if="searching" class="settings-result-pane">
                  <SearchHighlight :text="b.t(SETTINGS_PANES.find((p) => p.id === group.pane)!.title)" :words="words" />
                  <span class="settings-result-separator" aria-hidden="true">›</span>
                </span>
                <span><SearchHighlight :text="group.title" :words="words" /></span>
              </h3>
              <PasswordImport v-if="group.key === 'password-import'" settings />
              <div v-else v-for="row in group.rows" :key="row.id" class="setting-row" :class="{ 'setting-engine-row': row.id === 'engine' }">
                <div class="setting-description">
                  <label :for="`setting-${row.id}-${tabId}`">
                    <SearchHighlight :text="row.title" :words="words" /><span v-if="row.id === 'horizontal-tabs'" class="horizontal-tabs-beta">BETA</span>
                  </label>
                  <p v-if="row.detail" :id="`setting-${row.id}-${tabId}-detail`"><SearchHighlight :text="row.detail" :words="words" /></p>
                </div>
                <button
                  v-if="row.kind === 'toggle'"
                  :id="`setting-${row.id}-${tabId}`"
                  class="setting-toggle"
                  role="switch"
                  :disabled="row.forcedOn"
                  :aria-checked="!!value(row)"
                  :aria-label="row.title"
                  :aria-describedby="row.detail ? `setting-${row.id}-${tabId}-detail` : undefined"
                  @click="toggle(row)"
                >
                  <span />
                </button>
                <select
                  v-else-if="row.kind === 'select'"
                  :id="`setting-${row.id}-${tabId}`"
                  class="setting-select"
                  :class="{ 'setting-engine-select': row.id === 'engine' }"
                  :aria-label="row.title"
                  :aria-describedby="row.detail ? `setting-${row.id}-${tabId}-detail` : undefined"
                  :value="value(row)"
                  @change="select(row, $event)"
                >
                  <button v-if="row.id === 'engine'" type="button">
                    <!-- Vue's HTML tag list does not include selectedcontent yet. -->
                    <component :is="'selectedcontent'" />
                  </button>
                  <option v-for="[id, label] in row.options" :key="id" :value="id">
                    <template v-if="row.id === 'engine'">
                      <span class="setting-option-icon" aria-hidden="true">
                        <img v-if="engineIcons[id]" :src="engineIcons[id]" alt="" width="16" height="16" />
                        <Icon v-else name="search" :size="16" />
                      </span>
                      <span class="setting-option-label">{{ label }}</span>
                    </template>
                    <template v-else>{{ label }}</template>
                  </option>
                </select>
                <form
                  v-else-if="row.kind === 'input'"
                  class="setting-input-form"
                  @submit.prevent="saveInput(row.id)"
                >
                  <input
                    v-if="row.id === 'custom'"
                    :id="`custom-${tabId}`"
                    v-model="custom"
                    :aria-label="b.t('搜索地址')"
                    placeholder="https://example.com/search?q=%s"
                    maxlength="2048"
                    @change="saveInput(row.id)"
                  /><input
                    v-else
                    v-model="folder"
                    :aria-label="b.t('下载文件夹')"
                    :placeholder="b.t('系统下载文件夹')"
                    maxlength="1024"
                    @change="saveInput(row.id)"
                  /><button type="submit" class="setting-button">{{ b.t('保存') }}</button>
                </form>
                <button
                  v-else-if="row.kind === 'button'"
                  :id="`setting-${row.id}-${tabId}`"
                  class="setting-button"
                  :disabled="(row.id === 'default' && !b.native) || (row.id === 'clear-data' && b.dataClearPending)"
                  :aria-label="row.id === 'onboarding' ? b.t('打开欢迎引导') : row.id === 'clear-data' ? row.title : row.action"
                  @click="action(row)"
                >
                  <SearchHighlight :text="row.action!" :words="words" />
                </button>
                <span v-else class="setting-status"><SearchHighlight :text="row.action!" :words="words" /></span>
              </div>
              <div v-if="group.key === 'sidebar-resize-animation' && !searching" class="setting-row motion-actions">
                <div class="setting-description"><p>{{ b.t('关闭的动画会直接跳到最终状态。开启的动画仍遵循“减少动态效果”和系统设置。') }}</p></div>
                <button class="setting-button" type="button" @click="setAnimations(true)">{{ b.t('全部开启') }}</button>
                <button class="setting-button" type="button" @click="setAnimations(false)">{{ b.t('全部关闭') }}</button>
                <button class="setting-button" type="button" @click="setAnimations()">{{ b.t('恢复预设') }}</button>
              </div>
              <ul v-if="b.dataClear && group.rows.some((row) => row.id === 'clear-data')" class="settings-clear-results" aria-live="polite">
                <li v-for="result in b.dataClear.results" :key="result.kind">
                  <span>{{ b.t(clearLabels[result.kind]) }}</span>
                  <span>{{ b.t(result.ok === null ? '正在清除…' : result.ok ? '已清除' : '清除失败，请重试') }}</span>
                </li>
              </ul>
            </section>
            <SettingsSitePermissions v-if="visiblePermissions.length" v-model:more="morePermissions" :tab-id="tabId"
              :kinds="visiblePermissions" :words="words" @open="openPermission" />
            <section
              v-if="showSpaces"
              class="settings-group"
              :aria-label="b.t('你的工作区')"
            >
              <div class="settings-group-heading">
                <h3 :class="{ 'settings-result-heading': searching }">
                  <span v-if="searching" class="settings-result-pane">
                    <SearchHighlight :text="b.t('工作区')" :words="words" />
                    <span class="settings-result-separator" aria-hidden="true">›</span>
                  </span>
                  <span><SearchHighlight :text="b.t('你的工作区')" :words="words" /></span>
                </h3>
                <button
                  class="setting-button"
                  :disabled="b.state.spaces.length >= 16"
                  @click="editSpace()"
                >
                  {{ b.t('新建工作区') }}
                </button>
              </div>
              <div
                v-for="space in visibleSpaces"
                :key="space.id"
                class="setting-row space-setting"
                draggable="true"
                @dragstart="
                  $event.dataTransfer?.setData('text/era-space', space.id)
                "
                @dragover.prevent
                @drop.prevent="dropSpace($event, space.id)"
              >
                <span class="space-color-tile" :data-color="space.color" :style="tileStyle(space)">
                  <SpaceGlyph v-if="space.icon" :icon="space.icon" :size="16" />
                  <Icon v-else name="spaces" :size="18" />
                </span>
                <div class="setting-description">
                  <strong><SearchHighlight :text="space.name" :words="words" /></strong>
                  <p>
                    {{ b.t('{count} 个标签页', { count: tabCounts.get(space.id) ?? 0 }) }} ·
                    {{ b.t('{count} 个固定项', { count: pinCounts.get(space.id) ?? 0 }) }}
                  </p>
                </div>
                <div class="setting-inline-actions">
                  <button
                    class="setting-button"
                    :aria-label="b.t('编辑 {name}', { name: space.name })"
                    @click="editSpace(space)"
                  >
                    {{ b.t('编辑') }}</button
                  ><button
                    class="icon-button"
                    :aria-label="b.t('删除 {name}', { name: space.name })"
                    :disabled="b.state.spaces.length <= 1"
                    @click="
                      pending = {
                        kind: 'space',
                        id: space.id,
                        title: b.t('删除“{name}”？', { name: space.name }),
                        detail:
                          b.t('此工作区的标签页与固定项将被移除，共用的常用网站保留。此操作无法撤销。'),
                      }
                    "
                  >
                    <Icon name="trash" />
                  </button>
                </div>
              </div>
              <p class="setting-hint">{{ b.t('拖动工作区调整顺序。') }}</p>
            </section>
            <section
              v-if="showShortcuts"
              class="settings-group"
              :aria-label="b.t('快捷键列表')"
            >
              <div class="settings-group-heading">
                <h3 :class="{ 'settings-result-heading': searching }"><span><SearchHighlight :text="b.t('快捷键')" :words="words" /></span></h3>
                <button
                  class="setting-button"
                  @click="
                    recording = '';
                    update('shortcuts', {});
                  "
                >
                  {{ b.t('恢复默认') }}
                </button>
              </div>
              <p class="setting-hint">
                {{ b.t('点击按键开始录制，Esc 取消，Backspace 清除。Ctrl + 1–9 用于切换工作区。') }}
              </p>
              <div
                v-for="item in visibleShortcuts"
                :key="item.id"
                class="setting-row"
              >
                <div class="setting-description">
                  <strong><SearchHighlight :text="item.title" :words="words" /></strong>
                  <p><SearchHighlight :text="item.group" :words="words" /></p>
                </div>
                <button
                  class="setting-shortcut"
                  :class="{ recording: recording === item.id }"
                  :aria-label="b.t('修改快捷键：{name}', { name: item.title })"
                  @click="
                    notice = '';
                    recording = recording === item.id ? '' : item.id;
                  "
                >
                  <kbd><SearchHighlight
                    :text="recording === item.id ? b.t('请按下组合键…') : item.keys"
                    :words="words"
                  /></kbd>
                </button>
              </div>
            </section>
            <p v-if="noResults" class="settings-empty">
              {{ b.t('没有找到与“{query}”匹配的设置。', { query: query.trim() }) }}
            </p>
            </template>
          </div>
          </Transition>
        </div>
      </div>
    </div>
    <div
      v-if="editing || pending"
      ref="modal"
      class="settings-local-scrim"
      @pointerdown.self="
        editing = undefined;
        pending = undefined;
      "
      @keydown.tab="trapFocus"
      @keydown.esc.stop="
        editing = undefined;
        pending = undefined;
      "
    >
      <section
        v-if="editing"
        class="settings-space-editor"
        role="dialog"
        aria-modal="true"
        :aria-label="editing === 'new' ? b.t('新建工作区') : b.t('编辑工作区')"
      >
        <header>
          <h2>{{ editing === "new" ? b.t('新建工作区') : b.t('编辑工作区') }}</h2>
          <button
            class="icon-button"
            :aria-label="b.t('关闭编辑')"
            @click="editing = undefined"
          >
            <Icon name="close" />
          </button>
        </header>
        <form @submit.prevent="saveSpace">
          <SpaceIdentityEditor v-model:name="spaceName" v-model:icon="spaceIcon" />
          <SpaceLookEditor
            :space="spaceLook"
            :dark="b.state.theme === 'dark'"
            @commit="spaceLook = $event"
            @preview="spaceLook = $event"
          />
          <p v-if="notice" role="status">{{ b.message(notice) }}</p>
          <footer>
            <button
              type="button"
              class="setting-button"
              @click="editing = undefined"
            >
              {{ b.t('取消') }}</button
            ><button class="primary-button">{{ b.t('保存') }}</button>
          </footer>
        </form>
      </section>
      <section
        v-else-if="pending"
        class="settings-space-editor"
        :role="pending.kind === 'data' ? 'dialog' : 'alertdialog'"
        aria-modal="true"
        :aria-label="pending.title"
        :aria-describedby="`settings-confirm-detail-${tabId}`"
      >
        <h2>{{ pending.title }}</h2>
        <p :id="`settings-confirm-detail-${tabId}`">{{ pending.detail }}</p>
        <div v-if="pending.kind === 'data'" class="settings-clear-options">
          <label v-for="[kind, label] in BROWSING_DATA_OPTIONS" :key="kind">
            <input type="checkbox" v-model="clearKinds" :value="kind" />
            <span>{{ b.t(label) }}</span>
          </label>
          <p v-if="clearKinds.includes('siteData')" role="status">{{ b.t('清除 Cookie 和网站数据会退出网站登录。') }}</p>
        </div>
        <footer>
          <button class="setting-button" @click="pending = undefined">
            {{ b.t(pending.kind === 'update' ? '稍后' : '取消') }}</button
            ><button class="primary-button" :disabled="pending.kind === 'data' && (!clearKinds.length || b.dataClearPending)" @click="confirm">
            {{ pending.kind === "update" ? b.t('确认更新并重启') : pending.kind === "space" ? b.t('删除工作区') : b.t('确认清除') }}
          </button>
        </footer>
      </section>
    </div>
  </section>
</template>
<style src="../../styles/settings.css"></style>
