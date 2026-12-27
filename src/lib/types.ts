export type SpaceColor =
  "sky" | "sage" | "sand" | "rose" | "lavender" | "mint" | "peach" | "graphite";
export interface Space {
  id: string;
  name: string;
  color: SpaceColor;
  /** 0 is solid. Absent means solid. */
  translucency?: number;
  /** Custom wheel hue, 0–1. Absent: the named color. */
  hue?: number;
  /** How much of that hue, 0–1. Absent with a hue means all of it. */
  tint?: number;
  /** 0 is near white, 1 is near black. Absent: follow the app theme. */
  brightness?: number;
  hue2?: number;
  tint2?: number;
  brightness2?: number;
  /** Gradient direction in degrees. 0 is left to right, 90 is top to bottom. */
  angle?: number;
  /** 0 is smooth. Absent means smooth. */
  grain?: number;
  /** Kubai preset ID or a custom emoji. Absent: the menu shows a workspace icon. */
  icon?: string;
  /** The tab this space was showing when the user left it; restored on switch back. */
  activeTab?: string;
}
export interface Tab {
  id: string;
  spaceId: string;
  title: string;
  url: string;
  pinned: boolean;
  bookmarkId?: string;
  unloaded?: boolean;
  loading?: boolean;
  favicon?: string;
  splitWith?: string;
  /** The tab's sound is muted (persisted with the session). */
  muted?: boolean;
  /** Zoom set for this tab by Ctrl+wheel. */
  zoom?: number;
  /** A rename from the tab context menu; the page title stays in `title`. */
  customTitle?: string;
  /** Unix seconds the tab was last shown, for fading and the Clear button. */
  lastActivated?: number;
}
export type DownloadState =
  | "inProgress"
  | "paused"
  | "finished"
  | "failed"
  | "blocked"
  | "cancelled";
/** One row of the downloads panel, persisted by the native host. */
export interface DownloadItem {
  id: string;
  url: string;
  path: string;
  filename: string;
  received: number;
  total: number;
  state: DownloadState;
  failure?: string;
  started: number;
  finished?: number;
  /** The host refreshes this from disk: a finished file may be moved already. */
  exists?: boolean;
}
export interface Favorite {
  id: string;
  title: string;
  url: string;
  favicon?: string;
  splitWith?: string;
  spaceId?: string;
}
export interface PinFolder {
  id: string;
  name: string;
  color?: import("./pin-folders").PinFolderColor;
  collapsed: boolean;
  pins: string[];
}
export interface PinLayout {
  root: string[];
  folders: PinFolder[];
}
export interface BrowserState {
  /** Absent in existing profiles: onboarding is already complete. */
  onboarding?: import("./onboarding").OnboardingState;
  spaces: Space[];
  tabs: Tab[];
  activeSpace: string;
  activeTab: string;
  favorites: Favorite[];
  pins?: Favorite[];
  extensionPins?: string[];
  pinLayouts?: Record<string, PinLayout>;
  libraryVersion?: number;
  closed: Tab[];
  theme: "light" | "dark";
  sidebarCollapsed: boolean;
  /** Fully hidden mode omits the reveal button as well. */
  sidebarHidden?: boolean;
  /** Preferred width in CSS pixels; absent uses the responsive default. */
  sidebarWidth?: number;
  /** Preferred left share for each split. The tab IDs also identify its original orientation. */
  splitRatios?: { left: string; right: string; ratio: number }[];
  settings?: import("./settings").Settings;
  newTab?: import("./new-tab").NewTabSettings;
  /** Per-site zoom by normalized host; 100% is stored as absence. */
  siteZoom?: Record<string, number>;
  /** Exact HTTP(S) hostnames that automatic tab sleep skips. */
  awakeSites?: string[];
  readerPreferences?: import("./reader").ReaderPreferences;
  /** Legacy session preference; the restored framed layout ignores this flag. */
  borderless?: boolean;
}
export interface HistoryEntry {
  title: string;
  url: string;
}
export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
  corners?: [number, number, number, number];
}
export interface Layout {
  primary: Rect;
  sidebar?: Rect | null;
  secondary?: Rect;
  viewport?: { width: number; height: number };
}
export interface Point {
  x: number;
  y: number;
}
export type PeekPhase = "opening" | "open" | "closing";
export interface ReadAloudState {
  id: string;
  phase: "loading" | "speaking" | "paused";
}
export type Command = { type: string; [key: string]: unknown };
export interface ScreenshotPreview {
  ticket: string;
  title: string;
  image: string;
  width: number;
  height: number;
  right: number;
  bottom: number;
  canCopy: boolean;
}
declare global {
  const __APP_VERSION__: string;
  interface Window {
    ipc?: { postMessage(message: string): void };
    chrome?: { webview?: {
      postMessage(message: string): void;
      addEventListener(type: "message", listener: (event: MessageEvent<unknown>) => void): void;
      removeEventListener(type: "message", listener: (event: MessageEvent<unknown>) => void): void;
    } };
    __ERA_NATIVE__?: boolean;
    __ERA_INPRIVATE__?: boolean;
    __ERA_PLATFORM__?: "linux";
    __ERA_POPUP__?: boolean;
    __ERA_DRAG_CHANNEL__?: string;
    __ERA_INITIAL_STATE__?: BrowserState;
    __ERA_SECURE_DNS_PREFERENCE_FAILED__?: boolean;
    __ERA_WEB_RTC_PREFERENCE_FAILED__?: boolean;
    __ERA_DEVTOOLS_MCP_FROM_ENV__?: boolean;
    __ERA_UPDATE_RESTART__?: boolean;
    __ERA_RECEIVE__?: (event: {
      type: string;
      maximized?: boolean;
      visible?: boolean;
      reader?: import("./reader").ReaderState;
      readAloud?: ReadAloudState | null;
      importSources?: import("./import").ImportSource[];
      importBusy?: boolean;
      extensions?: import("./extensions").ExtensionsState;
      size?: [number, number] | null;
      rect?: Rect;
      defaultBrowser?: { http: boolean; https: boolean };
      ratio?: number;
      preferredRatio?: number | null;
      width?: number;
      reset?: boolean;
      leftWidth?: number;
      down?: boolean;
      resizing?: boolean;
      state?: BrowserState;
      patch?: import("./state-snapshot").StatePatch;
      entries?: HistoryEntry[];
      requestId?: string;
      historyPage?: import("./history").HistoryPageData;
      canUndo?: boolean;
      ok?: boolean;
      suggestions?: string[];
      message?: string;
      phase?: string | null;
      channel?: string;
      version?: string;
      offerId?: string | null;
      hasDriveDownload?: boolean;
      source?: string;
      action?: string;
      peek?: Tab | null;
      canSplit?: boolean;
      id?: string;
      other?: string;
      background?: string;
      backgrounds?: (string | null)[] | null;
      backgroundReady?: boolean;
      pane?: number;
      ticket?: number;
      origin?: Point | null;
      surface?: string | null;
      images?: Record<string, string>;
      switcher?: import("./tab-switcher").TabSwitcherState | null;
      image?: string | null;
      kept?: string[];
      popup?: Record<string, unknown>;
      pageMenu?: import("./context-menu").PageContextMenu | null;
      screenshotPreview?: ScreenshotPreview | null;
      layer?: number;
      count?: number;
      active?: number;
      canFindBoth?: boolean;
      findPane?: import("./find").FindPane | null;
      /** Page zoom factor, and whether a page is playing sound. */
      factor?: number;
      playing?: boolean;
      mediaOutcome?: import("./now-playing").MediaOutcome;
      mediaDetails?: import("./now-playing").NowPlayingDetails | null;
      /** A background page went to sleep (true) or woke up (false). */
      asleep?: boolean;
      /** The pages asleep right now, sent when a UI renderer becomes ready. */
      ids?: string[];
      /** The full downloads list. */
      items?: DownloadItem[];
      permissionPrompt?: import("./permissions").PermissionPrompt | null;
      permissionTabs?: string[];
      agent?: string;
      rules?: import("./permissions").PermissionRule[];
    }) => void;
  }
}
