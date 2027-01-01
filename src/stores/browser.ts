import { computed, onScopeDispose, ref, shallowRef, watch } from "vue";
import { defineStore } from "pinia";
import { animationEnabled, animationIds, type AnimationId } from "../lib/animations";
import type { Settings } from "../lib/settings";
import { initialState, reduce } from "../lib/preview";
import type {
  Command,
  DownloadItem,
  HistoryEntry,
  Tab,
  Rect,
  Favorite,
  Point,
  PeekPhase,
  ReadAloudState,
  ScreenshotPreview,
} from "../lib/types";
import { address, host } from "../lib/address";
import { normalizeFindQuery, type FindPane } from "../lib/find";
import type { ReaderState } from "../lib/reader";
import type { ExtensionsState } from "../lib/extensions";
import { samePermissionScope, type PermissionPrompt, type PermissionRule, type PermissionScope } from "../lib/permissions";
import { nowSeconds } from "../lib/tab-meta";
import { activeDownloadCount, isActiveDownload } from "../lib/downloads";
import { SHORTCUTS, SIDEBAR_DENSITY_STORAGE_KEY, isUpdateSource, updateSourceFor, type UpdateSource, sameShortcut, settingsFor, shortcutFor, shortcutText, sidebarDensityFor, type BrowsingDataKind, type SettingsPane, type UpdateChannel } from "../lib/settings";
import { upgradeLibrary } from "../lib/bookmarks";
import { onboardingPreview, ONBOARDING_PREVIEW_KEY } from "../lib/onboarding";
import type { LookFields } from "../lib/space-look";
import type { ImportRequest, ImportSource } from "../lib/import";
import { NEW_TAB_STORAGE_KEY, newTabSettings, type NewTabSettings } from "../lib/new-tab";
import { interfaceLanguage, LANGUAGE_STORAGE_KEY, translate, translateMessage } from "../lib/language";
import { applySnapshot, applySnapshotPatch, expandSnapshot, type StatePatch } from "../lib/state-snapshot";
import { useNowPlaying } from "../lib/now-playing";
import { tabSwitcherIds, type TabSwitcherInput, type TabSwitcherState } from "../lib/tab-switcher";
import { compareHistory, historyMatches, type HistoryEdit, type HistoryQuery, type HistoryReply, type HistoryVisit } from "../lib/history";
import type { ContextMenuBackdrop, PageContextMenu } from "../lib/context-menu";
import { AWAKE_SITES_STORAGE_KEY, normalizeAwakeSites } from "../lib/tab-sleep";
const WORKSPACE_HINTS_STORAGE_KEY = "rove.workspaceNumberHints";
const ONE_SPACE_PER_SWIPE_KEY = "rove.oneSpacePerSwipe";

type MotionSettings = Pick<Settings, "animationOverrides" | "reduceMotion" | "sidebarResizeAnimation">;
function sameMotion(a: MotionSettings, b: MotionSettings) {
  return a.reduceMotion === b.reduceMotion && a.sidebarResizeAnimation === b.sidebarResizeAnimation &&
    animationIds.every(id => a.animationOverrides[id] === b.animationOverrides[id]);
}

export const useBrowser = defineStore("browser", () => {
  const inPrivate = window.__ERA_INPRIVATE__ === true;
  const native = Boolean(window.__ERA_NATIVE__ && window.ipc);
  const linux = native && window.__ERA_PLATFORM__ === "linux";
  const nativePopup = native && !linux;
  const popupWindow = Boolean(window.__ERA_POPUP__);
  const windowDeactivations = ref(0);
  const workspaceHints = ref(false);
  const pendingNewTab: NewTabSettings[] = [];
  const contextMenu = ref<{ x: number; y: number; tab?: Tab; favorite?: Favorite; pinFolder?: { spaceId: string; id?: string } }>();
  const contextMenuModal = ref(false);
  const pageContextMenu = ref<PageContextMenu>();
  const screenshotPreview = shallowRef<ScreenshotPreview>();
  const contextMenuBackdrops = shallowRef<ContextMenuBackdrop[]>([]);
  let contextMenuBackdropTicket = 0;
  const popupArea = ref<Rect>({ x: 240, y: 32, width: 1032, height: 780 });
  const commandAnchor = ref<Rect>();
  const permissionPrompt = ref<PermissionPrompt>();
  const permissionTabs = ref(new Set<string>());
  const permissionRules = ref<PermissionRule[]>([]);
  const splitResize = ref<{ id: string; other: string; ratio: number; resizing: boolean; preferredRatio?: number }>();
  const splitHovered = ref(false);
  const windowMaximized = ref(false);
  const touchpadDown = ref<boolean>();
  const splitClick = ref(0);
  const splitControls = ref<{ x: number; y: number; gap: number; id: string; other: string }>();
  const sidebarResize = ref<{ width: number; resizing: boolean; reset: boolean; leftWidth?: number }>();
  const sidebarResizing = ref(false);
  const hoverPreview = ref<{ id: string; frame: Rect; opacity: number; phase: string; closing: boolean; ticket: number; instant: boolean }>();
  const previewAnimationDone = ref(0);
  const state = ref(upgradeLibrary((native && window.__ERA_INITIAL_STATE__ && structuredClone(window.__ERA_INITIAL_STATE__)) || onboardingPreview(initialState()))),
    history = ref<HistoryEntry[]>([]),
    suggestions = ref<string[]>([]),
    recent = ref<string[]>([]),
    error = ref("");
  const commandHistoryEntries = shallowRef<HistoryEntry[]>();
  const commandHistory = computed(() => commandHistoryEntries.value ?? history.value);
  let commandHistoryTimer: ReturnType<typeof setTimeout> | undefined;
  let commandHistoryTicket = 0;

  function searchCommandHistory(query: string) {
    clearTimeout(commandHistoryTimer);
    const ticket = ++commandHistoryTicket;
    commandHistoryTimer = setTimeout(() => send({ type: "history", query, ticket }), 100);
  }

  function resetCommandHistory() {
    clearTimeout(commandHistoryTimer);
    commandHistoryTicket++;
    commandHistoryEntries.value = undefined;
  }

  const historyReply = shallowRef<HistoryReply>();
  const historyVersion = ref(0);
  const canUndoHistory = ref(false);
  const previewHistory = new Map<string, HistoryVisit>();
  let previewHistoryUndo: HistoryVisit[] = [];

  function historyChanged(canUndo?: boolean) {
    if (canUndo !== undefined) canUndoHistory.value = canUndo;
    history.value = [];
    commandHistoryEntries.value = undefined;
    historyVersion.value++;
  }

  function previewHistoryPage(requestId: string, { query, sort = "date", before, since, until, urls }: HistoryQuery) {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    const limit = words.length ? 300 : 200;
    const allowed = urls && new Set(urls);
    const matching = Array.from(previewHistory.values()).filter((entry) =>
      historyMatches(entry, words)
      && (!allowed || allowed.has(entry.url))
      && (since === undefined || entry.visited >= since)
      && (until === undefined || entry.visited < until)
      && (!before || compareHistory(entry, before, sort) > 0));
    matching.sort((a, b) => compareHistory(a, b, sort));
    const entries = matching.slice(0, limit);
    queueMicrotask(() => {
      historyReply.value = { requestId, page: { entries, next: matching.length > limit ? entries.at(-1)! : null } };
    });
  }

  function previewHistoryEdit(requestId: string, change: HistoryEdit) {
    queueMicrotask(() => {
      if (change.action === "undo") {
        for (const visit of previewHistoryUndo) {
          const current = previewHistory.get(visit.url);
          previewHistory.set(visit.url, current ? { ...current, visitCount: current.visitCount + visit.visitCount } : visit);
        }
        previewHistoryUndo = [];
      } else {
        const urls = change.action === "remove" ? new Set(change.urls) : undefined;
        const removed = [...previewHistory.values()].filter((visit) => change.action === "clear"
          ? change.since === null || visit.visited >= change.since
          : urls!.has(visit.url));
        for (const visit of removed) previewHistory.delete(visit.url);
        if (removed.length) previewHistoryUndo = removed;
      }
      historyReply.value = { requestId, ok: true };
      historyChanged(previewHistoryUndo.length > 0);
    });
  }
  const websiteLanguageKey = "rove:website-language";
  const animationsKey = "rove:animation-overrides";
  const sidebarRightKey = "rove:sidebar-right";
  const horizontalTabsKey = "rove:horizontal-tabs";
  const sidebarAnimationKey = "rove:sidebar-resize-animation";
  // Native preferences live in the session database. The standalone preview
  // stores its supported preferences locally.
  if (!native && !popupWindow) {
    try {
      const saved = localStorage.getItem(NEW_TAB_STORAGE_KEY);
      if (saved) state.value.newTab = newTabSettings(JSON.parse(saved));
    } catch { /* A blocked storage area must not prevent opening a tab. */ }
    try {
      const saved = localStorage.getItem(LANGUAGE_STORAGE_KEY);
      if (saved) state.value.settings = settingsFor({ ...state.value.settings, language: interfaceLanguage(saved) });
    } catch { /* Keep the default language. */ }
    try {
      const websiteLanguage = JSON.parse(localStorage.getItem(websiteLanguageKey) ?? '""');
      state.value.settings = settingsFor({ ...state.value.settings, websiteLanguage });
    } catch { /* Keep the default website language. */ }
    try {
      if (localStorage.getItem(sidebarRightKey) === "true")
        state.value.settings = settingsFor({ ...state.value.settings, sidebarRight: true });
    } catch { /* Keep the default left side. */ }
    try {
      if (localStorage.getItem(horizontalTabsKey) === "true")
        state.value.settings = settingsFor({ ...state.value.settings, horizontalTabs: true });
    } catch { /* Keep the default vertical tabs. */ }
    try {
      const saved = localStorage.getItem(SIDEBAR_DENSITY_STORAGE_KEY);
      if (saved) state.value.settings = settingsFor({ ...state.value.settings, sidebarDensity: sidebarDensityFor(saved) });
    } catch { /* Keep the default sidebar density. */ }
    try {
      const saved = localStorage.getItem(animationsKey);
      if (saved) state.value.settings = settingsFor({ ...state.value.settings, animationOverrides: JSON.parse(saved) });
    } catch { /* Keep the selected preset. */ }
    try {
      if (localStorage.getItem(sidebarAnimationKey) === "full")
        state.value.settings = settingsFor({ ...state.value.settings, sidebarResizeAnimation: "full" });
    } catch { /* Keep live resizing. */ }
    try {
      const enabled = localStorage.getItem(WORKSPACE_HINTS_STORAGE_KEY) === "true";
      if (enabled) state.value.settings = settingsFor({ ...state.value.settings, workspaceNumberHints: true });
    } catch { /* Keep the hints off. */ }
    try {
      if (localStorage.getItem(ONE_SPACE_PER_SWIPE_KEY) === "true")
        state.value.settings = settingsFor({ ...state.value.settings, oneSpacePerSwipe: true });
    } catch { /* Keep continuous switching enabled. */ }
    watch(() => state.value.newTab, (value) => {
      try { localStorage.setItem(NEW_TAB_STORAGE_KEY, JSON.stringify(newTabSettings(value))); } catch { /* Keep the current layout in memory. */ }
    }, { deep: true });
    try {
      const saved = localStorage.getItem(AWAKE_SITES_STORAGE_KEY);
      if (saved) state.value.awakeSites = normalizeAwakeSites(JSON.parse(saved));
    } catch { /* Keep the default exceptions. */ }
    watch(() => state.value.awakeSites, (sites) => {
      try { localStorage.setItem(AWAKE_SITES_STORAGE_KEY, JSON.stringify(normalizeAwakeSites(sites))); } catch { /* Keep exceptions in memory. */ }
    });
  }
  const commandOpen = ref(false),
    quitOpen = ref(false),
    thumbnails = ref<Record<string, string>>({}),
    downloadThumbnails = shallowRef<Record<string, string>>({}),
    tabSwitcher = shallowRef<TabSwitcherState>(),
    previewTarget = ref<string>(),
    previewHiddenTicket = ref(0),
    previewDismissals = ref(0),
    previewPresentedTicket = ref(0),
    previewFailures = ref<Record<string, boolean>>({}),
    peek = ref<Tab | null>(null),
    nativePeekCanSplit = ref(false),
    previewPeekSource = ref<string>(),
    peekBackground = ref<Record<number, string>>({}),
    peekBackgroundReady = ref(true),
    peekOrigin = ref<Point | null>(null),
    peekPhase = ref<PeekPhase>("open"),
    peekTicket = ref(0),
    peekMoving = ref(0),
    peekSurface = ref<{ ticket: number; image: string | null } | null>(null),
    commandMode = ref<"new" | "edit">("new"),
    commandTabId = ref<string | null>(null),
    deskOpen = ref(false),
    libraryOpen = ref(false),
    librarySpaces = ref(false),
    settingsOpen = ref(false),
    browserMenuOpen = ref(false),
    browserMenuAnchor = ref<Rect>(),
    spaceCreation = ref<LookFields & { name: string; icon?: string }>(),
    spaceEditor = ref<string>(),
    spaceThemeRect = ref<Rect>(),
    spaceIconRect = ref<Rect>(),
    spacePreview = ref<{ id: string; look: LookFields }>(),
    dragging = ref(false),
    tabSplitGuide = ref<"left" | "right">(),
    findOpen = ref(false),
    findQuery = ref(""),
    findCount = ref(0),
    findActive = ref(0),
    findCanSearchBoth = ref(false),
    findBoth = ref(false),
    findResults = ref<Partial<Record<FindPane, { count: number; active: number }>>>({}),
    findSelectedPane = ref<FindPane>("left"),
    findTicket = ref(0),
    findFocusTicket = ref(0),
    pageZoom = ref(1),
    reader = ref<ReaderState>({ id: null, waiting: null, closing: false, available: [], rect: null }),
    readAloud = ref<ReadAloudState | null>(null),
    audio = ref<Record<string, boolean>>({}),
    /** Zigzag TabSleep: loaded pages the host put to sleep, by tab id. */
    asleep = ref<Record<string, boolean>>({}),
    zoomNotice = ref<{ ticket: number; factor: number } | null>(null),
    actionToast = ref<{ ticket: number; message: string; action?: string } | null>(null),
    copyResult = ref<{ requestId: string; ok: boolean }>(),
    /** Whether an undoable close batch is recent enough for the sidebar Undo. */
    undoAvailable = ref(false),
    downloads = ref<DownloadItem[]>([]),
    downloadsOpen = ref(false),
    /** Clock for tab fading and the Clear button's stale check. */
    now = ref(nowSeconds());
  let zoomNoticeTimer: ReturnType<typeof setTimeout> | undefined;
  let zoomNoticeTicket = 0;
  let actionToastTimer: ReturnType<typeof setTimeout> | undefined;
  let actionToastTicket = 0;
  let undoTimer: ReturnType<typeof setTimeout> | undefined;
  type PreviewUndo = { entries: { index: number; tab: Tab }[]; active: string; blankIds: string[] };
  let previewUndo: PreviewUndo | null = null;
  // Aging is displayed in minutes, so a minute tick is enough; the popup layer
  // never renders tabs and does not need its own interval.
  if (!popupWindow) setInterval(() => { now.value = nowSeconds(); }, 60_000);
  const active = computed(() =>
    state.value.tabs.find((t) => t.id === state.value.activeTab),
  );
  function canOutputPage(action: "printPage" | "savePageAs") {
    const tab = action === "printPage" && peekPhase.value !== "closing"
      ? peek.value ?? active.value
      : active.value;
    return nativePopup && !!tab && /^https?:\/\//i.test(tab.url);
  }
  function browserShortcutLabel(key: number, shift = false) {
    const value = { key, ctrl: true, alt: false, shift };
    return SHORTCUTS.some(({ id }) => sameShortcut(shortcutFor(id, settings.value), value)) ? "" : shortcutText(value);
  }
  function pageOutputShortcut(action: "printPage" | "savePageAs") {
    return browserShortcutLabel(action === "printPage" ? 80 : 83);
  }
  function outputPage(action: "printPage" | "savePageAs") {
    if (!canOutputPage(action) || commandOpen.value || deskOpen.value || settingsOpen.value || spaceFormOpen.value) return;
    browserMenuOpen.value = false;
    send({ type: action });
  }
  function canScreenshot() {
    const tab = peek.value ?? active.value;
    return native && (!peek.value || peekPhase.value === "open")
      && !!tab && !tab.loading && /^https?:\/\//i.test(tab.url);
  }
  function screenshot(copy: boolean) {
    if (!canScreenshot()) return;
    browserMenuOpen.value = false;
    send({ type: "pageScreenshot", copy });
  }
  function canReadAloud() {
    const tab = peek.value ?? active.value;
    return native && !!tab && /^https?:\/\//i.test(tab.url);
  }
  function readAloudLabel() {
    const phase = readAloud.value?.phase;
    return t(phase === "loading" ? "取消朗读" : phase === "speaking" ? "暂停朗读"
      : phase === "paused" ? "继续朗读" : "朗读网页");
  }
  function toggleReadAloud() {
    if (!nativePopup || !settings.value.readAloudEnabled || commandOpen.value || deskOpen.value || settingsOpen.value || spaceFormOpen.value) return;
    browserMenuOpen.value = false;
    send({ type: "readAloud" });
  }
  function stopReadAloud() {
    browserMenuOpen.value = false;
    send({ type: "readAloudStop" });
  }
  const peekCanSplit = computed(() => {
    const source = active.value;
    return !!peek.value && peekPhase.value !== "closing" && (native
      ? nativePeekCanSplit.value
      : !!source && source.id === previewPeekSource.value
        && source.spaceId === peek.value.spaceId && /^https?:\/\//i.test(source.url)
        && !source.splitWith && !state.value.tabs.some((tab) => tab.splitWith === source.id));
  });
  const splitPartner = computed(() => {
    const id = active.value?.splitWith;
    return id ? state.value.tabs.find(tab => tab.id === id) : undefined;
  });
  const audibleTabs = computed(() => new Set(Object.keys(audio.value).filter(id => audio.value[id])));
  const nowPlaying = useNowPlaying(
    () => state.value.tabs,
    () => audibleTabs.value,
    () => [state.value.activeTab || undefined, splitPartner.value?.id, peek.value?.id],
    send,
  );
  const space = computed(
    () =>
      state.value.spaces.find((s) => s.id === state.value.activeSpace) ||
      state.value.spaces[0],
  );
  const favoriteById = computed(() => new Map(state.value.favorites.map(mark => [mark.id, mark])));
  const tabs = computed(() =>
    state.value.tabs.filter(t => t.spaceId === state.value.activeSpace && !(t.bookmarkId && favoriteById.value.has(t.bookmarkId))),
  );
  // A regular tab update need not rebuild every pinned row in the sidebar.
  const liveBookmarks = computed<Map<string, Tab>>((previous) => {
    const live = new Map<string, Tab>();
    for (const tab of state.value.tabs) if (tab.bookmarkId) live.set(tab.bookmarkId, tab);
    if (previous?.size !== live.size) return live;
    for (const [id, tab] of live) if (previous.get(id) !== tab) return live;
    return previous;
  });
  const savedBookmarks = computed(() => new Map([...(state.value.pins || []), ...state.value.favorites].map(mark => [mark.id, mark])));
  const activeBookmark = computed(() => active.value?.bookmarkId ? savedBookmarks.value.get(active.value.bookmarkId) : undefined);
  watch(libraryOpen, open => {
    if (!open) {
      downloadThumbnails.value = {};
      librarySpaces.value = false;
    }
  });
  const activeDownloads = computed(() => activeDownloadCount(downloads.value));
  // Settings updates send the whole form. Keep successive clicks cumulative
  // while earlier native snapshots are still on their way back.
  const pendingMotion = shallowRef<MotionSettings>();
  const settings = computed(() => Object.assign(settingsFor(state.value.settings), pendingMotion.value));
  const animationOn = (id: AnimationId) => animationEnabled(settings.value, id);
  // Both the main shell and the native popup have their own document.
  watch(() => animationIds.filter(id => !animationOn(id)).join(" "), disabled => {
    document.documentElement.dataset.animationsOff = disabled;
  }, { immediate: true });
  if (!native) watch(() => settings.value.defaultPageZoom, (factor) => { pageZoom.value = factor; });
  watch(() => settings.value.workspaceNumberHints, (enabled) => {
    if (!enabled) workspaceHints.value = false;
    if (!native && !popupWindow) {
      try { localStorage.setItem(WORKSPACE_HINTS_STORAGE_KEY, String(enabled)); } catch { /* Keep the preference in memory. */ }
    }
  });
  if (!native && !popupWindow) watch(() => settings.value.oneSpacePerSwipe, (enabled) => {
    try { localStorage.setItem(ONE_SPACE_PER_SWIPE_KEY, String(enabled)); } catch { /* Use the in-memory setting. */ }
  });
  const language = computed(() => settings.value.language);
  function t(source: string, values?: Record<string, string | number>) {
    return translate(language.value, source, values);
  }
  function message(source: string) {
    return translateMessage(language.value, source);
  }
  watch(language, (value) => {
    document.documentElement.lang = value;
  }, { immediate: true });
  if (!native && !popupWindow) {
    watch(() => JSON.stringify(settings.value.animationOverrides), value => {
      try { localStorage.setItem(animationsKey, value); } catch { /* Keep the preference in memory. */ }
    });
    watch(() => settings.value.sidebarResizeAnimation, value => {
      try { localStorage.setItem(sidebarAnimationKey, value); } catch { /* Keep the preference in memory. */ }
    });
    watch(() => settings.value.websiteLanguage, (value) => {
      try { localStorage.setItem(websiteLanguageKey, JSON.stringify(value)); } catch { /* Keep the preference in memory. */ }
    });
    watch(language, (value) => {
      try { localStorage.setItem(LANGUAGE_STORAGE_KEY, value); } catch { /* Keep the preference in memory. */ }
    });
    watch(() => settings.value.sidebarRight, value => {
      try { localStorage.setItem(sidebarRightKey, String(value)); } catch { /* Keep the preference in memory. */ }
    });
    watch(() => settings.value.horizontalTabs, value => {
      try { localStorage.setItem(horizontalTabsKey, String(value)); } catch { /* Keep the preference in memory. */ }
    });
    watch(() => settings.value.sidebarDensity, (value) => {
      try { localStorage.setItem(SIDEBAR_DENSITY_STORAGE_KEY, value); } catch { /* Keep the preference in memory. */ }
    });
  }
  const updatePhases = ["idle", "checking", "current", "ahead", "downloading", "ready", "extracting", "installing", "error"] as const;
  type UpdatePhase = (typeof updatePhases)[number];
  type UpdateStatus = { phase: UpdatePhase; channel?: UpdateChannel; source?: UpdateSource; version?: string; message: string; offerId?: string; hasDriveDownload?: boolean };
  const idleUpdate: UpdateStatus = { phase: "idle", message: "" };
  const reportedUpdate = ref<UpdateStatus>(idleUpdate);
  const updateSource = computed(() => updateSourceFor(settings.value));
  const platformUpdateChannel = computed(() => linux ? "canary" : settings.value.updateChannel);
  const platformUpdateSource = computed(() => linux ? "gitlab" : updateSource.value);
  const updateStatus = computed(() =>
    reportedUpdate.value.channel === platformUpdateChannel.value
      && reportedUpdate.value.source === platformUpdateSource.value ? reportedUpdate.value : idleUpdate,
  );
  const updating = computed(() => ["checking", "downloading", "extracting", "installing"].includes(updateStatus.value.phase));
  const canCancelUpdate = computed(() => ["checking", "downloading", "ready"].includes(updateStatus.value.phase));
  function cancelUpdate() {
    if (!native || !canCancelUpdate.value) return;
    send({ type: "updateCancel" });
    reportedUpdate.value = idleUpdate;
  }
  function checkUpdates() {
    if (updating.value) return;
    if (!native) {
      reportedUpdate.value = { phase: "error", channel: settings.value.updateChannel, source: updateSource.value, message: "请在 Rove 桌面版中检查更新。" };
      return;
    }
    send({ type: "updateCheck" });
  }
  let promptedUpdate: string | undefined;
  function claimUpdatePrompt(offerId: string) {
    if (!native || updateStatus.value.phase !== "ready" || updateStatus.value.offerId !== offerId || promptedUpdate === offerId) return false;
    promptedUpdate = offerId;
    return true;
  }
  function installUpdate(offerId: string) {
    if (native && updateStatus.value.phase === "ready" && updateStatus.value.offerId === offerId)
      send({ type: "updateInstall", offerId });
  }
  function openUpdateDrive(offerId: string) {
    const offer = updateStatus.value;
    if (native && (offer.phase === "ready" || offer.phase === "error") && offer.hasDriveDownload && offer.offerId === offerId)
      send({ type: "updateOpenDrive", offerId });
  }
  watch([platformUpdateChannel, platformUpdateSource], ([channel, source]) => {
    if (reportedUpdate.value.channel !== channel || reportedUpdate.value.source !== source) reportedUpdate.value = idleUpdate;
  }, { flush: "sync" });
  const importSources = ref<ImportSource[]>([]);
  const importBusy = ref(false);
  const extensions = ref<ExtensionsState>({ items: null, review: null, preview: null, previewPending: false, completion: null, removal: null, popup: false, busy: false, progress: null, error: null });
  const extensionBackground = shallowRef<{ rect: Rect; image: string }[]>([]);
  const extensionMenuAnchor = ref<Rect & { tabId?: string; extensionId?: string }>();
  const pinnedExtensions = computed(() => (state.value.extensionPins ?? []).flatMap(id => {
    const item = extensions.value.items?.find(item => item.id === id);
    return item ? [item] : [];
  }));
  function placeExtensionMenu(trigger: HTMLElement, tabId?: string, extensionId?: string) {
    const { x, y, width, height } = trigger.getBoundingClientRect();
    extensionMenuAnchor.value = { x, y, width, height, tabId, extensionId };
  }
  function toggleExtensionMenu(trigger: HTMLElement, tabId?: string, extensionId?: string) {
    const open = extensionMenuAnchor.value;
    if (open && open.tabId === tabId && open.extensionId === extensionId) {
      extensionMenuAnchor.value = undefined;
      return;
    }
    placeExtensionMenu(trigger, tabId, extensionId);
  }
  const extensionView = ref<{ phase: "ready" | "error"; size?: [number, number]; message?: string }>();
  const codexSharedTab = ref<string>();
  const mcpCheck = ref<{ agent: string; time: string }>();
  const agentActiveTab = ref<string>();
  let agentTimer: ReturnType<typeof setTimeout> | undefined;
  const defaultBrowser = ref<{ http: boolean; https: boolean }>();
  const importPhase = ref("checking");
  function scanImports() { importPhase.value = "checking"; if (native) send({ type: "importScan" }); }
  function runImport(request: ImportRequest) { importPhase.value = "importing"; if (native) send({ type: "importRun", request }); }
  function importPasswords() { importPhase.value = "importing"; if (native) send({ type: "importPasswords" }); }
  const onboardingOpen = computed(() => state.value.onboarding?.completed === false);
  let openDefaultSettings = false;
  function finishOnboarding(makeDefault: boolean) {
    openDefaultSettings = makeDefault && native && !(defaultBrowser.value?.http && defaultBrowser.value?.https);
    send({ type: "onboardingAdvance", step: "ready" });
  }
  // Let the browser entrance finish before Windows Settings takes focus.
  function onboardingDismissed() {
    if (!state.value.onboarding?.completed || !openDefaultSettings) return;
    openDefaultSettings = false;
    send({ type: "systemSettings" });
  }
  watch(error, message => {
    if (message && onboardingOpen.value) openDefaultSettings = false;
  });
  function openOnboarding() {
    commandOpen.value = false; settingsOpen.value = false; deskOpen.value = false;
    closeSpaceEditor();
    closeSpaceCreation();
    contextMenu.value = undefined; downloadsOpen.value = false; closeFind();
    send({ type: "onboardingOpen" });
  }
  if (!native && new URLSearchParams(location.search).has("onboarding")) {
    watch(state, (value) => {
      try { localStorage.setItem(ONBOARDING_PREVIEW_KEY, JSON.stringify(value)); } catch { /* Preview remains usable without storage. */ }
    }, { deep: true });
  }
  function shortcutLabel(id: string) {
    const binding = shortcutFor(id, settings.value);
    return binding ? shortcutText(binding) : "";
  }
  function shortcutTitle(title: string, id: string) {
    const label = shortcutLabel(id);
    return label ? `${title} (${label})` : title;
  }
  const dataClear = ref<{ requestId: string; results: { kind: BrowsingDataKind; ok: boolean | null }[] }>();
  const dataClearPending = computed(() => dataClear.value?.results.some((result) => result.ok === null) ?? false);
  function clearBrowsingData(kinds: BrowsingDataKind[]) {
    if (!native || !kinds.length || dataClearPending.value) return;
    const requestId = crypto.randomUUID();
    dataClear.value = { requestId, results: kinds.map((kind) => ({ kind, ok: null })) };
    send({ type: "clearBrowsingData", requestId, kinds });
  }
  function closeSpaceEditor() {
    spaceEditor.value = undefined;
    spacePreview.value = undefined;
  }
  function toggleSpaceEditor(id: string) {
    if (inPrivate) return;
    closeSpaceCreation();
    if (spaceEditor.value === id) {
      closeSpaceEditor();
      return;
    }
    commandOpen.value = false;
    deskOpen.value = false;
    settingsOpen.value = false;
    contextMenu.value = undefined;
    closeDownloads();
    closeFind();
    if (peek.value) send({ type: "peekClose" });
    error.value = "";
    spaceEditor.value = id;
  }
  function previewSpace(id: string, look: LookFields) {
    spacePreview.value = { id, look };
  }
  function closeSpaceCreation() {
    browserMenuOpen.value = false;
    spaceCreation.value = undefined;
  }
  function openSpaceCreation() {
    if (inPrivate) return;
    if (state.value.spaces.length >= 16) {
      error.value = "最多创建 16 个工作区";
      return;
    }
    commandOpen.value = false;
    deskOpen.value = false;
    settingsOpen.value = false;
    contextMenu.value = undefined;
    browserMenuOpen.value = false;
    closeSpaceEditor();
    closeDownloads();
    closeFind();
    if (peek.value) send({ type: "peekClose" });
    error.value = "";
    if (!settings.value.horizontalTabs && state.value.sidebarCollapsed) send({ type: "sidebar" });
    spaceCreation.value = { name: "", color: "graphite" };
  }
  watch(() => state.value.activeSpace, (id) => {
    if (spaceEditor.value && spaceEditor.value !== id) closeSpaceEditor();
    closeSpaceCreation();
  });
  watch(() => state.value.sidebarCollapsed, (collapsed) => {
    if (collapsed) {
      closeSpaceEditor();
      browserMenuOpen.value = false;
    }
  });
  watch([commandOpen, deskOpen, settingsOpen], ([command, desk, settings]) => {
    if ((command || desk || settings) && spaceEditor.value) closeSpaceEditor();
    if (command || desk || settings) closeSpaceCreation();
  });
  function openSettings(pane?: SettingsPane) {
    if (inPrivate) return;
    commandOpen.value = false; settingsOpen.value = false; deskOpen.value = false;
    closeSpaceEditor();
    closeSpaceCreation();
    send({ type: "settingsOpen", ...(pane ? { pane } : {}) });
  }
  function openHistory() {
    commandOpen.value = false; settingsOpen.value = false; deskOpen.value = false;
    contextMenu.value = undefined;
    closeSpaceEditor();
    closeSpaceCreation();
    closeDownloads();
    closeFind();
    send({ type: "historyOpen" });
  }
  const spaceFormOpen = computed(() => Boolean(spaceCreation.value || spaceEditor.value));
  const shellOverlay = computed(() => quitOpen.value || commandOpen.value || deskOpen.value ||
    settingsOpen.value || browserMenuOpen.value || Boolean(spaceCreation.value) || dragging.value);
  const overlay = computed(() => shellOverlay.value || Boolean(contextMenu.value) ||
    Boolean(spaceEditor.value && (!linux || spaceThemeRect.value || spaceIconRect.value)));
  // The Linux shell normally sits below its native page widgets. A menu
  // contained entirely in the sidebar doesn't need to hide those widgets.
  const sidebarContextMenu = computed(() => linux && Boolean(contextMenu.value) &&
    !contextMenuModal.value && !shellOverlay.value && !downloadsOpen.value &&
    !splitControls.value && !state.value.sidebarCollapsed && !settings.value.horizontalTabs);
  watch(() => state.value.sidebarCollapsed, (collapsed) => {
    if (linux && collapsed) contextMenu.value = undefined;
  });
  function send(c: Command) {
    if (
      ![
        "layout",
        "peekLayout",
        "peekMotionStart",
        "peekMotionComplete",
        "history",
        "historyPage",
        "suggest",
        "overlay",
        "tabDropTarget",
        "thumbnails",
        "tabSwitcher",
        "tabPreview",
        "tabPreviewRefresh",
        "nowPlayingDetails",
        "windowChrome",
        "resizeAppearance",
        "popupState",
        "popupLayer",
        "popupReady",
        "captureContextMenuBackdrop",
        "pageContextMenuResult",
      ].includes(c.type)
    )
      error.value = "";
    try {
      if (native) {
        if (c.type === "settingsUpdate") {
          const next = c.settings as Settings;
          if (!sameMotion(next, settings.value)) {
            const { animationOverrides, reduceMotion, sidebarResizeAnimation } = next;
            pendingMotion.value = { animationOverrides, reduceMotion, sidebarResizeAnimation };
          }
        }
        if (c.type === "newTabUpdate") {
          const next = newTabSettings(c.settings);
          pendingNewTab.push(next);
          state.value.newTab = next;
          c = { ...c, settings: next };
        }
        window.ipc!.postMessage(JSON.stringify(c));
      }
      else if (c.type === "window" && c.action === "maximize") {
        windowMaximized.value = !windowMaximized.value;
      } else if (c.type === "historyPage") {
        previewHistoryPage(String(c.ticket), c as Command & HistoryQuery);
      } else if (c.type === "historyEdit") {
        previewHistoryEdit(String(c.ticket), c.change as HistoryEdit);
      } else if (c.type === "permissionRule") {
        const scope = c.scope as PermissionScope;
        const rules = permissionRules.value.filter(([current]) => !samePermissionScope(current, scope));
        if (typeof c.allowed === "boolean") rules.push([scope, c.allowed]);
        permissionRules.value = rules;
      } else if (c.type === "clearBrowsingData" && c.kind === "history") {
        previewHistory.clear();
        previewHistoryUndo = [];
        state.value.closed = [];
        historyChanged(false);
      } else if (c.type === "window" && c.action === "close") {
        quitOpen.value = settings.value.askBeforeQuit;
      } else if (c.type === "quitResponse") {
        if (quitOpen.value && c.confirm && c.always) {
          state.value = reduce(state.value, { type: "settingsUpdate", settings: { ...settings.value, askBeforeQuit: false } });
        }
        quitOpen.value = false;
      } else if (c.type === "tabPreview") {
        if (!c.rect) previewHiddenTicket.value = Number(c.ticket);
      } else if (c.type.startsWith("tabPreview")) {
        // Standalone UI previews never create or capture real pages.
      } else if (c.type === "peekOpen") {
        const url = address(String(c.url));
        if (!url.startsWith("http")) throw Error("Peek 仅支持网页");
        previewPeekSource.value = state.value.activeTab;
        peek.value = {
          id: crypto.randomUUID(),
          spaceId: state.value.activeSpace,
          title: host(url),
          url,
          pinned: false,
        };
        peekBackground.value = {};
        peekBackgroundReady.value = true;
        peekOrigin.value = (c.origin as Point) || null;
        peekPhase.value = "opening";
        peekTicket.value = 1;
        peekMoving.value = 0;
        peekSurface.value = null;
      } else if (
        c.type === "peekClose" ||
        (c.type === "close" && !c.id && peek.value)
      ) {
        if (peek.value && peekPhase.value !== "closing") {
          peekPhase.value = "closing";
          peekTicket.value++;
          peekMoving.value = 0;
          peekSurface.value = {
            ticket: peekTicket.value,
            image: peekSurface.value?.image || null,
          };
        }
      } else if (c.type === "peekMotionStart") {
        if (c.id === peek.value?.id && c.ticket === peekTicket.value)
          peekMoving.value = peekTicket.value;
      } else if (c.type === "peekMotionComplete") {
        if (c.id === peek.value?.id && c.ticket === peekTicket.value) {
          if (peekPhase.value === "opening") peekPhase.value = "open";
          else if (peekPhase.value === "closing") {
            peek.value = null;
            peekBackground.value = {};
          }
        }
      } else if (c.type === "peekPromote" || c.type === "peekSplit") {
        if (c.type === "peekSplit" && (!peekCanSplit.value || c.id !== peek.value?.id)) return;
        if (peek.value) {
          const source = state.value.activeTab;
          const next = reduce(JSON.parse(JSON.stringify(state.value)), {
            type: "new",
            url: peek.value.url,
          });
          state.value = c.type === "peekSplit"
            ? reduce(next, { type: "split", id: source, other: next.activeTab })
            : next;
        }
        peek.value = null;
        peekBackground.value = {};
      } else if (c.type === "peekBackdropFailed") {
        if (c.id === peek.value?.id && c.ticket === peekTicket.value) {
          peek.value = null;
          peekBackground.value = {};
          error.value = "无法解码 Peek 背景，请重试";
        }
      } else if (c.type === "navigate" && !c.id && peek.value) {
        const url = address(String(c.url));
        if (!url.startsWith("http")) throw Error("Peek 仅支持网页");
        peek.value = { ...peek.value, url, title: host(url) };
      } else {
        const batchClose = ["clearStep", "closeOthers", "closeBelow"].includes(c.type);
        const beforeTabs = batchClose
          ? state.value.tabs.map((tab) => ({ ...tab }))
          : [];
        const beforeActive = state.value.activeTab;
        state.value = reduce(JSON.parse(JSON.stringify(state.value)), c);
        if ((c.type === "new" || c.type === "navigate") && settings.value.rememberHistory) {
          const tab = c.id ? state.value.tabs.find((tab) => tab.id === c.id) : active.value;
          if (tab && host(tab.url)) {
            const visitCount = (previewHistory.get(tab.url)?.visitCount ?? 0) + 1;
            previewHistory.set(tab.url, { url: tab.url, title: tab.title, visited: Math.floor(nowSeconds()), visitCount });
          }
        }
        if (c.type === "historyOpen") historyVersion.value++;
        // The native host confirms batch closes with an action toast; the
        // standalone preview mirrors both the message and a real Undo batch.
        if (batchClose && beforeTabs.length) {
          const alive = new Set(state.value.tabs.map((tab) => tab.id));
          const removed = beforeTabs.filter((tab) => !alive.has(tab.id));
          if (removed.length) {
            previewUndo = {
              entries: removed.map((tab) => ({
                index: beforeTabs.findIndex((item) => item.id === tab.id),
                tab,
              })),
              active: beforeActive,
              blankIds: state.value.tabs
                .filter((tab) => !beforeTabs.some((item) => item.id === tab.id))
                .map((tab) => tab.id),
            };
            armUndoWindow();
            notify(`已关闭 ${removed.length} 个标签`);
          }
        }
        if (
          [
            "new",
            "historyOpen",
            "activate",
            "bookmarkOpen",
            "space",
            "spaceCreate",
            "restore",
            "move",
            "tabPlace",
            "close",
          ].includes(c.type)
        ) {
          peek.value = null;
          peekBackground.value = {};
        }
      }
    } catch (e) {
      if (c.type === "settingsUpdate") pendingMotion.value = undefined;
      error.value = String(e);
    }
  }
  function openCommand(mode: "new" | "edit" = "new", tabId: string | null = null) {
    closeSpaceCreation();
    error.value = "";
    commandMode.value = mode;
    commandTabId.value = tabId;
    commandOpen.value = true;
  }
  function cycle(reverse = false) {
    const list = [
      ...state.value.favorites.flatMap((f) => liveBookmarks.value.get(f.id) || []),
      ...(state.value.pins || []).flatMap(f => {
        const tab = f.spaceId === state.value.activeSpace && liveBookmarks.value.get(f.id);
        return tab && !tab.unloaded ? tab : [];
      }),
      ...tabs.value.filter((t) => !t.pinned),
    ];
    const i = list.findIndex((t) => t.id === state.value.activeTab);
    const t = list[(i + (reverse ? -1 : 1) + list.length) % list.length];
    if (t) send({ type: "activate", id: t.id });
  }
  let tabSwitcherTimer: ReturnType<typeof setTimeout> | undefined;
  function switchTab(input: TabSwitcherInput) {
    if (native) {
      send({ type: "tabSwitcher", ...input });
      return;
    }
    const session = tabSwitcher.value;
    if (input.action !== "step") {
      clearTimeout(tabSwitcherTimer);
      tabSwitcher.value = undefined;
      if (session && input.action === "commit") {
        const id = input.id ?? session.selected;
        if (session.ids.includes(id) && id !== state.value.activeTab && state.value.tabs.some((tab) => tab.id === id)) {
          send({ type: "activate", id });
        }
      }
      return;
    }
    if (overlay.value || peek.value || downloadsOpen.value || permissionPrompt.value) return;
    const ids = session?.ids ?? tabSwitcherIds(state.value.tabs, state.value.activeTab, recent.value);
    if (ids.length < 2) return;
    const index = session ? ids.indexOf(session.selected) : 0;
    const selected = ids[(index + (input.reverse ? -1 : 1) + ids.length) % ids.length]!;
    tabSwitcher.value = { ids, selected, visible: session?.visible ?? false };
    if (!session) {
      tabSwitcherTimer = setTimeout(() => {
        if (tabSwitcher.value) tabSwitcher.value = { ...tabSwitcher.value, visible: true };
      }, 120);
    }
  }
  if (!native) {
    watch([overlay, () => state.value.activeTab], () => {
      if (tabSwitcher.value) switchTab({ action: "cancel" });
    });
    onScopeDispose(() => clearTimeout(tabSwitcherTimer));
  }
  const findStepPane = computed<FindPane>(() => {
    const selected = findSelectedPane.value;
    const other = selected === "left" ? "right" : "left";
    return !findResults.value[selected]?.count && findResults.value[other]?.count ? other : selected;
  });
  function clearFindResults() {
    findCount.value = 0;
    findActive.value = 0;
    findResults.value = {};
  }
  function resetFind() {
    findOpen.value = false;
    findQuery.value = "";
    findCanSearchBoth.value = false;
    findBoth.value = false;
    findSelectedPane.value = "left";
    clearFindResults();
  }
  /** ⌘F/Ctrl+F. The host owns the WebView2 find session; in the standalone
   * preview there is no page, so the bar only demonstrates its own layout. */
  function openFind() {
    if (native) send({ type: "findOpen" });
    else {
      resetFind();
      findOpen.value = true;
      findTicket.value++;
    }
  }
  function closeFind() {
    resetFind();
    if (native) send({ type: "findClose" });
  }
  function setFindQuery(value: string) {
    if (!findOpen.value) return;
    findQuery.value = normalizeFindQuery(value);
    clearFindResults();
    if (native) send({ type: "findStart", query: findQuery.value, both: findBoth.value });
  }
  function setFindBoth(value: boolean, query: string) {
    if (!findCanSearchBoth.value || findBoth.value === value) return;
    findBoth.value = value;
    findSelectedPane.value = "left";
    setFindQuery(query);
  }
  function findStep(backwards = false) {
    if (native) send({ type: "findNext", backwards, pane: findBoth.value ? findStepPane.value : undefined });
  }
  /** Zoom the current page or reset it to the default page zoom. */
  function zoom(action: "in" | "out" | "reset") {
    if (native) send({ type: "zoom", action });
  }
  /** Mute or unmute a tab's sound; the host owns the WebView2 controller. */
  function toggleMute(tab?: Tab | null) {
    if (!tab) return;
    if (native) {
      send({ type: "mute", id: tab.bookmarkId || tab.id, muted: !tab.muted });
    } else {
      const live = state.value.tabs.find((item) => item.id === tab.id);
      if (live) live.muted = !live.muted;
    }
  }
  function showZoomNotice(factor: number) {
    zoomNotice.value = { ticket: ++zoomNoticeTicket, factor };
    clearTimeout(zoomNoticeTimer);
    zoomNoticeTimer = setTimeout(() => {
      zoomNotice.value = null;
    }, 1200);
  }
  /** Bottom action toast: Clear/Close batch confirms and the Copy-link hint. */
  function notify(message: string, action?: string, duration = 2400) {
    actionToast.value = { ticket: ++actionToastTicket, message, action };
    clearTimeout(actionToastTimer);
    actionToastTimer = setTimeout(() => {
      actionToast.value = null;
    }, duration);
  }
  function dismissToast() {
    actionToast.value = null;
    clearTimeout(actionToastTimer);
  }
  /** Keeps the sidebar's Clear turned into Undo for the same window as the toast. */
  function armUndoWindow() {
    undoAvailable.value = true;
    clearTimeout(undoTimer);
    undoTimer = setTimeout(() => {
      undoAvailable.value = false;
    }, 4000);
  }
  function undoBatch() {
    clearTimeout(undoTimer);
    undoAvailable.value = false;
    if (native) {
      send({ type: "undoBatch" });
      return;
    }
    const batch = previewUndo;
    previewUndo = null;
    if (!batch) return;
    try {
      state.value = reduce(
        structuredClone(JSON.parse(JSON.stringify(state.value))),
        {
          type: "restoreBatch",
          entries: batch.entries,
          active: batch.active,
          blankIds: batch.blankIds,
        },
      );
      notify(`已恢复 ${batch.entries.length} 个标签`);
    } catch (e) {
      error.value = String(e);
    }
  }
  function toggleDownloads(open?: boolean) {
    const next = open ?? !downloadsOpen.value;
    if (next) {
      commandOpen.value = false;
      deskOpen.value = false;
      settingsOpen.value = false;
      contextMenu.value = undefined;
      closeSpaceEditor();
      closeSpaceCreation();
    }
    // Reveal the sidebar trigger when opened from a page shortcut.
    if (next && !settings.value.horizontalTabs && state.value.sidebarCollapsed) send({ type: "sidebar" });
    downloadsOpen.value = next;
  }
  function closeDownloads() {
    downloadsOpen.value = false;
  }
  /** Runs a panel action; the standalone preview mutates its own list so the
   * panel stays usable without the native host. */
  function downloadAction(action: string, id?: string) {
    if (native) {
      send({ type: "downloadAction", id, action });
      return;
    }
    const items = downloads.value;
    if (action === "clearFinished") {
      downloads.value = items.filter(isActiveDownload);
      return;
    }
    if (action === "openFolder") return;
    if (!id || !items.some((item) => item.id === id)) return;
    const change = (patch: Partial<DownloadItem>) => {
      downloads.value = items.map((item) => (item.id === id ? { ...item, ...patch } : item));
    };
    const now = Math.floor(Date.now() / 1000);
    if (action === "pause") change({ state: "paused" });
    else if (action === "resume") change({ state: "inProgress" });
    else if (action === "cancel") change({ state: "cancelled", finished: now, exists: false });
    else if (action === "remove") downloads.value = items.filter((item) => item.id !== id);
  }
  // Only the main UI reports shared visibility to the page accelerator.
  watch(downloadsOpen, (open) => {
    if (native && !popupWindow) send({ type: "downloadsPanel", open });
  });
  window.__ERA_RECEIVE__ = (e) => {
    if (e.type === "windowState" && typeof e.maximized === "boolean") {
      windowMaximized.value = e.maximized;
      return;
    }
    if (e.type === "copyResult" && e.requestId && typeof e.ok === "boolean") {
      copyResult.value = { requestId: e.requestId, ok: e.ok };
      return;
    }
    if (e.type === "touchpadContact" && typeof e.down === "boolean") {
      touchpadDown.value = e.down;
      return;
    }
    if (e.type === "screenshotPreview" && popupWindow) screenshotPreview.value = e.screenshotPreview ?? undefined;
    if (e.type === "pageContextMenu" && popupWindow) {
      if (e.pageMenu || pageContextMenu.value?.ticket === e.ticket) pageContextMenu.value = e.pageMenu ?? undefined;
    }
    if (e.type === "contextMenuBackdrop" && e.ticket === contextMenuBackdropTicket && e.rect && e.image && e.layer !== undefined) {
      contextMenuBackdrops.value = [...contextMenuBackdrops.value, { layer: e.layer, rect: e.rect, image: e.image }];
    }
    if (e.type === "windowDeactivated" && !popupWindow) {
      workspaceHints.value = false;
      windowDeactivations.value++;
    }
    if (e.type === "workspaceHints") workspaceHints.value = settings.value.workspaceNumberHints && e.visible === true;
    if (e.type === "permissionState") {
      permissionPrompt.value = e.permissionPrompt ?? undefined;
      permissionTabs.value = new Set(e.permissionTabs);
    }
    if (e.type === "permissionRules" && e.rules) permissionRules.value = e.rules;
    if (e.type === "quitConfirmation") quitOpen.value = Boolean(e.visible);
    if (e.type === "readerState" && e.reader) reader.value = e.reader;
    if (e.type === "readAloudState") readAloud.value = e.readAloud ?? null;
    if (e.type === "mcpChecked" && e.agent) {
      mcpCheck.value = { agent: e.agent, time: new Date().toLocaleString() };
    }
    if (e.type === "codexSharing") {
      codexSharedTab.value = e.id ?? undefined;
      if (agentActiveTab.value !== e.id) agentActiveTab.value = undefined;
    }
    if (e.type === "codexActivity") {
      agentActiveTab.value = e.id;
      clearTimeout(agentTimer);
      agentTimer = setTimeout(() => { agentActiveTab.value = undefined; }, 15000);
    }
    if (e.type === "sidebarResize" && typeof e.width === "number" && Number.isFinite(e.width))
      sidebarResize.value = { width: e.width, resizing: Boolean(e.resizing), reset: Boolean(e.reset), leftWidth: e.leftWidth };
    if (e.type === "splitResize" && e.id && e.other && typeof e.ratio === "number" && Number.isFinite(e.ratio))
      splitResize.value = {
        id: e.id, other: e.other, ratio: e.ratio, resizing: Boolean(e.resizing),
        preferredRatio: e.preferredRatio ?? undefined,
      };
    if (e.type === "splitHover") splitHovered.value = Boolean(e.visible);
    if (e.type === "splitClick") splitClick.value++;
    if (e.type === "tabPreviewPresented" && e.ticket !== undefined) previewPresentedTicket.value = e.ticket;
    if (e.type === "tabPreviewUnavailable" && e.id) previewFailures.value[e.id] = true;
    if (e.type === "tabPreviewHidden" && e.ticket !== undefined) previewHiddenTicket.value = e.ticket;
    if (e.type === "tabPreviewDismissed") previewDismissals.value++;
    if (linux && e.type === "sidebarMenuDismissed" && sidebarContextMenu.value) contextMenu.value = undefined;
    if (e.type === "popupState" && e.popup) receivePopup(e.popup);
    if (e.type === "tabSwitcher") tabSwitcher.value = e.switcher ?? undefined;
    if (e.type === "downloadThumbnails" && e.images && libraryOpen.value) downloadThumbnails.value = e.images;
    if (e.type === "thumbnails" && e.images) thumbnails.value = e.images;
    if (e.type === "thumbnail" && e.id) {
      const allowed = new Set(e.kept || Object.keys(thumbnails.value));
      const next = Object.fromEntries(
        Object.entries(thumbnails.value).filter(([id]) => allowed.has(id)),
      );
      if (e.image) { next[e.id] = e.image; delete previewFailures.value[e.id]; }
      else delete next[e.id];
      thumbnails.value = next;
    }
    if (e.type === "peek") {
      if (peek.value?.id !== e.peek?.id) {
        // Replace the session and its cached images in one Vue update. Reopening
        // must not briefly clear a backdrop already covering live native windows.
        peekBackground.value = Object.fromEntries(
          (e.backgrounds || []).flatMap((image, pane) =>
            image ? [[pane, image]] : [],
          ),
        );
        peekBackgroundReady.value = e.backgroundReady ?? !native;
        peekSurface.value = null;
        peekMoving.value = 0;
      }
      peekPhase.value = e.phase === "opening" || e.phase === "closing" ? e.phase : "open";
      peekTicket.value = e.ticket || 0;
      peekOrigin.value = e.origin || null;
      nativePeekCanSplit.value = e.canSplit ?? false;
      peek.value = e.peek ?? null;
    }
    if (
      e.type === "peekSurface" &&
      e.id === peek.value?.id &&
      e.ticket === peekTicket.value
    )
      peekSurface.value = { ticket: e.ticket, image: e.surface || null };
    if (
      e.type === "peekMoving" &&
      e.id === peek.value?.id &&
      e.ticket === peekTicket.value
    )
      peekMoving.value = e.ticket;
    if (
      e.type === "peekBackground" &&
      e.id === peek.value?.id &&
      (e.pane === 0 || e.pane === 1) &&
      e.background
    ) {
      peekBackground.value[e.pane] = e.background;
      if (e.backgroundReady) peekBackgroundReady.value = true;
    }
    if (e.type === "importState") {
      if (typeof e.importBusy === "boolean") importBusy.value = e.importBusy;
      if (e.importSources) importSources.value = e.importSources;
    }
    if (e.type === "extensionsState" && e.extensions) {
      extensions.value = { ...e.extensions, items: e.extensions.items ?? extensions.value.items };
      if (!e.extensions.popup) extensionBackground.value = [];
    }
    if (e.type === "extensionBackground" && extensions.value.popup && e.rect && e.image) {
      extensionBackground.value = [...extensionBackground.value, { rect: e.rect, image: e.image }];
    }
    if (e.type === "extensionView" && (e.phase === "ready" || e.phase === "error")) {
      extensionView.value = { phase: e.phase, size: e.size ?? undefined, message: e.message };
    }
    if (e.type === "defaultBrowser" && e.defaultBrowser) defaultBrowser.value = e.defaultBrowser;
    if (e.type === "updateStatus" && typeof e.message === "string" && (e.channel === "canary" || e.channel === "preview")) {
      const phase = updatePhases.find(phase => phase === e.phase) ?? "error";
      reportedUpdate.value = {
        phase,
        channel: e.channel,
        source: isUpdateSource(e.source) ? e.source : updateSource.value,
        version: e.version,
        message: e.message,
        offerId: phase === "ready" || phase === "error" ? e.offerId ?? undefined : undefined,
        hasDriveDownload: (phase === "ready" || phase === "error") && e.hasDriveDownload === true,
      };
    }
    if (e.type === "state" && e.state) {
      const receivedPatch = e.patch;
      let patch = receivedPatch;
      const sources = (s: typeof state.value) => new Map([...s.tabs, ...(s.pins || []), ...s.favorites].map(t => [t.id, t.url]));
      // In-place replacements compare URLs while patchRows already has both rows.
      // Only structural updates can remove IDs or move them between lists.
      const sourceChanges = !receivedPatch || ["tabs", "pins", "favorites"].some(key => key in receivedPatch.fields || receivedPatch.lists[key]?.order || receivedPatch.removed.includes(key));
      const previous = sourceChanges && Object.keys(thumbnails.value).length ? sources(state.value) : undefined;
      // Full snapshots can contain legacy sessions. Native patches have already
      // passed model repair and must not migrate the entire library again.
      const incoming = patch ? e.state : upgradeLibrary(structuredClone(e.state));
      // A blur save and a subsequent resize/name change can be in flight at
      // once. Keep the newest local draft until Rust acknowledges its value.
      if (pendingNewTab.length) {
        const acknowledged = JSON.stringify(newTabSettings(incoming.newTab));
        const index = pendingNewTab.findIndex((value) => JSON.stringify(value) === acknowledged);
        if (index >= 0) pendingNewTab.splice(0, index + 1);
        const newTab = pendingNewTab.at(-1) ?? incoming.newTab;
        if (patch) patch = { ...patch, fields: { ...patch.fields, newTab }, removed: patch.removed.filter(key => key !== "newTab") };
        else incoming.newTab = newTab;
      }
      if (patch) applySnapshotPatch(state.value, patch, sourceChanges ? undefined : id => { delete thumbnails.value[id]; });
      else applySnapshot(state.value, incoming);
      if (pendingMotion.value && (!patch || patch.fields.settings) &&
          sameMotion(pendingMotion.value, settingsFor(state.value.settings))) {
        pendingMotion.value = undefined;
      }
      if (previous) {
        const current = sources(state.value);
        for (const id of Object.keys(thumbnails.value)) {
          if (!current.has(id) || current.get(id) !== previous.get(id)) delete thumbnails.value[id];
        }
      }
      // Only membership changes can leave runtime state behind. Keep unchanged
      // maps so title/activation patches do not invalidate media and previews.
      if (!patch || "tabs" in patch.fields || patch.lists.tabs?.order) {
        const live = new Set(state.value.tabs.map(tab => tab.id));
        for (const id of Object.keys(audio.value)) if (!audio.value[id] || !live.has(id)) delete audio.value[id];
        for (const id of Object.keys(asleep.value)) if (!asleep.value[id] || !live.has(id)) delete asleep.value[id];
      }
    }
    if (e.type === "history" && e.entries) {
      if (e.ticket === undefined) history.value = e.entries;
      else if (commandOpen.value && e.ticket === commandHistoryTicket) commandHistoryEntries.value = e.entries;
    }
    if ((e.type === "historyPage" || e.type === "historyEdit") && e.requestId)
      historyReply.value = { requestId: e.requestId, page: e.historyPage, ok: e.ok };
    if (e.type === "historyChanged") historyChanged(e.canUndo);
    if (e.type === "historyRefresh") historyVersion.value++;
    if (e.type === "suggestions" && e.ticket === suggestTicket && e.suggestions && settings.value.searchSuggestions) suggestions.value = e.suggestions;
    if (e.type === "dataCleared") {
      if (e.ok && e.action === "history") history.value = [];
      const clear = dataClear.value;
      if (clear && clear.requestId === e.requestId && typeof e.ok === "boolean") {
        const result = clear.results.find(({ kind }) => kind === e.action);
        if (result) result.ok = e.ok;
      }
    }
    if (e.type === "error") {
      pendingMotion.value = undefined;
      error.value = e.message || "操作失败";
    }
    if (e.type === "findOpen") {
      resetFind();
      findOpen.value = true;
      findCanSearchBoth.value = e.canFindBoth === true;
      findTicket.value++;
    }
    if (e.type === "findFocus") findFocusTicket.value++;
    if (e.type === "findClosed") resetFind();
    if (e.type === "findMatches" && findOpen.value && findQuery.value) {
      const count = Math.max(0, e.count ?? 0);
      const active = Math.max(0, e.active ?? 0);
      if (findBoth.value && (e.findPane === "left" || e.findPane === "right")) {
        findResults.value = { ...findResults.value, [e.findPane]: { count, active } };
      } else if (!findBoth.value && !e.findPane) {
        findCount.value = count;
        findActive.value = active;
      }
    }
    if (e.type === "zoom" && typeof e.factor === "number" && Number.isFinite(e.factor))
      pageZoom.value = e.factor;
    if (e.type === "zoomNotice" && typeof e.factor === "number" && Number.isFinite(e.factor)) {
      showZoomNotice(e.factor);
    }
    if (e.type === "audio" && e.id && typeof e.playing === "boolean")
      audio.value = { ...audio.value, [e.id]: e.playing };
    if (e.type === "mediaResult" && e.id && typeof e.ticket === "number" && e.mediaOutcome)
      nowPlaying.complete(e.id, e.ticket, e.mediaOutcome);
    if (e.type === "nowPlayingDetails" && e.id && typeof e.ticket === "number")
      nowPlaying.receiveDetails(e.id, e.ticket, e.mediaDetails);
    if (e.type === "sleep" && e.id && typeof e.asleep === "boolean")
      asleep.value = { ...asleep.value, [e.id]: e.asleep };
    if (e.type === "sleepState" && Array.isArray(e.ids))
      asleep.value = Object.fromEntries(e.ids.map((id) => [id, true]));
    if (e.type === "downloads" && e.items) downloads.value = e.items;
    if (e.type === "toast" && e.message) {
      notify(e.message, e.action, e.action === "updateReady" ? 8000 : e.action === "undoBatch" ? 4000 : 2400);
      if (e.action === "undoBatch") armUndoWindow();
    }
    if (e.type === "shortcut") {
      if (e.action === "address") openCommand("edit");
      if (e.action === "new") openCommand();
      if (e.action === "desk") deskOpen.value = !deskOpen.value;
      if (e.action === "settings") openSettings();
      if (e.action === "historyOpen" && !popupWindow) openHistory();
      if (e.action === "downloads" && !popupWindow) toggleDownloads();
      if (e.action === "downloadsEscape" && !popupWindow) closeDownloads();
    }
  };
  let suggestTicket = 0;
  watch(() => [settings.value.searchSuggestions, settings.value.searchEngine], () => { suggestTicket++; suggestions.value = []; });
  watch(() => state.value.activeTab, (id) => {
    if (!id) return;
    recent.value = [id, ...recent.value.filter((item) => item !== id)].slice(0, 24);
  }, { immediate: true });
  // The host ends the find session on any tab/space transition as well; the UI
  // half hides the bar here so the floating layer and the page agree at once.
  watch(() => state.value.activeTab, () => {
    if (!findOpen.value) return;
    if (!native || popupWindow) closeFind();
    else resetFind();
  });
  function suggest(query: string) {
    suggestions.value = [];
    const ticket = ++suggestTicket;
    if (!linux && settings.value.searchSuggestions && settings.value.searchEngine === "google") send({ type: "suggest", query, ticket });
    return ticket;
  }
  // Only transient UI state crosses the trusted popup bridge. Each renderer keeps
  // its own DOM; native browser state continues to come from the host.
  let receivingPopup = false;
  watch([commandOpen, deskOpen, settingsOpen, contextMenu, spaceEditor, browserMenuOpen, spaceCreation, extensionMenuAnchor], (surfaces) => {
    if (surfaces.some(Boolean)) closeDownloads();
  });
  watch(() => peek.value?.id, (id) => { if (id) closeDownloads(); });
  if (popupWindow) {
    watch([contextMenu, pageContextMenu], ([sidebarMenu, pageMenu]) => {
      const ticket = ++contextMenuBackdropTicket;
      contextMenuBackdrops.value = [];
      if (sidebarMenu || pageMenu) send({ type: "captureContextMenuBackdrop", ticket });
    });
  }
  const popupFields = { commandOpen, commandMode, commandTabId, commandAnchor, deskOpen, settingsOpen, browserMenuOpen, browserMenuAnchor, spaceCreation, spaceEditor, spaceThemeRect, spaceIconRect, contextMenu, popupArea, splitControls, hoverPreview, previewTarget, previewAnimationDone, error, downloadsOpen, extensionMenuAnchor };
  function receivePopup(patch: Record<string, unknown>) {
    receivingPopup = true;
    for (const [key, value] of Object.entries(patch)) {
      // Only the shell edits an open creation draft. Replacing it with its IPC
      // echo would remount the form on every name, icon or theme change.
      if (key === "spaceCreation" && !popupWindow && spaceCreation.value && value) continue;
      if (key in popupFields) (popupFields[key as keyof typeof popupFields] as { value: unknown }).value = value ?? undefined;
    }
    receivingPopup = false;
  }
  for (const [key, value] of Object.entries(popupFields)) {
    watch(value, (next) => {
      if (!nativePopup || receivingPopup) return;
      // Cached favicons are already in native browser state and can exceed the
      // IPC message limit. Menus only need the saved item/controller identity.
      const patch = key === "contextMenu" && next
        ? JSON.parse(JSON.stringify(next, (name, value) => name === "favicon" ? undefined : value))
        : next ?? null;
      send({ type: "popupState", popup: { [key]: patch } });
    }, { deep: true, flush: "sync" });
  }
  if (native) {
    // Keep the transport base separate from reactive drafts and UI migrations.
    let snapshot = structuredClone(window.__ERA_INITIAL_STATE__!);
    const message = (event: MessageEvent<unknown>) => {
      if (!event.data || typeof event.data !== "object" || !("type" in event.data)) return;
      if (event.data.type === "statePatch") {
        const patch = event.data as StatePatch;
        snapshot = expandSnapshot(snapshot, patch);
        window.__ERA_RECEIVE__?.({ type: "state", state: snapshot, patch: snapshot.libraryVersion === 1 ? patch : undefined });
        return;
      }
      if (event.data.type === "state" && "state" in event.data) snapshot = event.data.state as typeof snapshot;
      // The sidebar's direct input listener owns its synchronous width feedback.
      if (event.data.type !== "sidebarResize") window.__ERA_RECEIVE__?.(event.data as Parameters<NonNullable<Window["__ERA_RECEIVE__"]>>[0]);
    };
    if (linux) {
      window.addEventListener("message", message);
      onScopeDispose(() => window.removeEventListener("message", message));
    } else {
      window.chrome?.webview?.addEventListener("message", message);
      onScopeDispose(() => window.chrome?.webview?.removeEventListener("message", message));
    }
  }
  send({ type: popupWindow ? "popupReady" : "ready" });
  // A failed installation reopens the old binary. Leave retries to the user.
  if (native && !popupWindow && !window.__ERA_UPDATE_RESTART__) {
    const checkOnStartup = () => {
      if (settings.value.autoCheckUpdates) checkUpdates();
    };
    if (onboardingOpen.value) watch(onboardingOpen, checkOnStartup, { once: true });
    else checkOnStartup();
  }
  return {
    inPrivate,
    windowMaximized,
    canOutputPage, pageOutputShortcut, outputPage,
    canScreenshot, screenshot, screenshotPreview,
    canReadAloud, readAloudLabel, toggleReadAloud, stopReadAloud,
    codexSharedTab,
    mcpCheck,
    agentActiveTab,
    importSources, importBusy, importPhase, scanImports, runImport, importPasswords, defaultBrowser, extensions, extensionBackground,
    extensionMenuAnchor, extensionView, pinnedExtensions, placeExtensionMenu, toggleExtensionMenu,
    onboardingOpen, openOnboarding, finishOnboarding, onboardingDismissed,
    native,
    linux,
    nativePopup,
    popupWindow,
    windowDeactivations,
    workspaceHints,
    contextMenu,
    pageContextMenu,
    contextMenuBackdrops,
    popupArea,
    commandAnchor,
    permissionPrompt,
    permissionTabs,
    permissionRules,
    splitResize,
    splitHovered,
    touchpadDown,
    splitClick,
    splitControls,
    sidebarResize,
    sidebarResizing,
    hoverPreview,
    previewAnimationDone,
    thumbnails,
    downloadThumbnails,
    tabSwitcher,
    switchTab,
    previewTarget,
    previewHiddenTicket,
    previewDismissals,
    previewPresentedTicket,
    previewFailures,
    peek,
    peekCanSplit,
    peekBackground,
    peekBackgroundReady,
    peekOrigin,
    peekPhase,
    peekTicket,
    peekMoving,
    peekSurface,
    state,
    settings,
    animationOn,
    language,
    message,
    t,
    updateStatus,
    updateSource,
    updating,
    checkUpdates,
    canCancelUpdate,
    cancelUpdate,
    installUpdate,
    claimUpdatePrompt,
    openUpdateDrive,
    shortcutLabel,
    shortcutTitle,
    dataClear,
    dataClearPending,
    clearBrowsingData,
    openSettings,
    openHistory,
    browserShortcutLabel,
    history,
    commandHistory,
    searchCommandHistory,
    resetCommandHistory,
    historyReply,
    historyVersion,
    canUndoHistory,
    suggestions,
    recent,
    error,
    findOpen,
    findQuery,
    findCount,
    findActive,
    findCanSearchBoth,
    findBoth,
    findResults,
    findSelectedPane,
    findStepPane,
    setFindBoth,
    findTicket,
    findFocusTicket,
    openFind,
    closeFind,
    setFindQuery,
    findStep,
    pageZoom,
    reader,
    readAloud,
    audio,
    nowPlayingCards: nowPlaying.cards,
    nowPlayingDetails: nowPlaying.details,
    requestNowPlayingDetails: nowPlaying.requestDetails,
    toggleMedia: nowPlaying.toggle,
    controlMedia: nowPlaying.control,
    hideMedia: nowPlaying.hide,
    mediaPaused: nowPlaying.paused,
    mediaPending: nowPlaying.pending,
    asleep,
    zoomNotice,
    zoom,
    toggleMute,
    actionToast,
    copyResult,
    notify,
    dismissToast,
    undoAvailable,
    undoBatch,
    downloads,
    downloadsOpen,
    activeDownloads,
    toggleDownloads,
    closeDownloads,
    downloadAction,
    now,
    active,
    splitPartner,
    space,
    tabs,
    favoriteById,
    liveBookmarks,
    savedBookmarks,
    activeBookmark,
    commandOpen,
    quitOpen,
    commandMode,
    commandTabId,
    deskOpen,
    libraryOpen,
    librarySpaces,
    settingsOpen,
    browserMenuOpen,
    browserMenuAnchor,
    spaceCreation,
    spaceFormOpen,
    openSpaceCreation,
    closeSpaceCreation,
    spaceEditor,
    spaceThemeRect,
    spaceIconRect,
    spacePreview,
    closeSpaceEditor,
    toggleSpaceEditor,
    previewSpace,
    dragging,
    tabSplitGuide,
    contextMenuModal,
    sidebarContextMenu,
    overlay,
    send,
    openCommand,
    cycle,
    suggest,
  };
});
