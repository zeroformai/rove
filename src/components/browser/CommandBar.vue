<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import Favicon from "../common/Favicon.vue";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";
import { isSettingsUrl, searchUrl } from "../../lib/settings";
import { isHistoryUrl } from "../../lib/address";
import {
  commandContext,
  completionAllowed,
  completionFromSites,
  keptCompletionSites,
  displayUrl,
  matchSite,
  nextCompletion,
  rankCommands,
  scopedResults,
  suggestionQuery,
  type CommandRow,
  type CompletionMatch,
  type SiteSearch,
} from "../../lib/command";
const b = useBrowser(),
  typed = ref(""),
  selected = ref(0),
  field = ref<HTMLInputElement>(),
  panel = ref<HTMLElement>(),
  scope = ref<SiteSearch>(),
  completion = ref<CompletionMatch>(),
  composing = ref(false);
let previous: HTMLElement | null = null,
  suggestTimer: ReturnType<typeof setTimeout>,
  typedBeforeScope = "",
  pointer: { x: number; y: number } | undefined;
const currentTab = computed(() => (
  b.commandTabId ? b.state.tabs.find((tab) => tab.id === b.commandTabId) : b.peek ?? b.active
));
const currentUrl = computed(() => currentTab.value?.url || "");
const editingAddress = computed(() => b.commandMode === "edit");
const editStyle = computed(() => {
  if (!editingAddress.value || !b.commandAnchor) return;
  const bar = b.commandAnchor, area = b.popupArea;
  return {
    left: area.x + "px", top: bar.y + "px", width: area.width + "px",
    height: Math.max(0, area.y + area.height - bar.y) + "px",
    "--edit-left": Math.max(0, bar.x - area.x) + "px",
    "--edit-width": bar.width + "px",
    "--edit-line": bar.height + "px",
  };
});
const currentPage = computed(() => editingAddress.value && !scope.value &&
  typed.value === currentUrl.value && /^https?:\/\//i.test(currentUrl.value));
const hinted = computed(() => scope.value ? undefined : matchSite(typed.value));
const suffix = computed(() => {
  const match = completion.value;
  if (!match || match.text.length <= typed.value.length) return "";
  return match.text.toLowerCase().startsWith(typed.value.toLowerCase()) ? match.text.slice(typed.value.length) : "";
});
const kept = computed(() => keptCompletionSites([
  ...b.state.tabs.map((tab) => tab.url),
  ...b.state.favorites.map((item) => item.url),
  ...(b.state.pins || []).map((item) => item.url),
]));
const foundCompletion = computed(() => completionFromSites(typed.value, b.commandHistory, kept.value));
const results = computed<CommandRow[]>(() => {
  if (scope.value) return scopedResults(scope.value, typed.value, b.suggestions, b.commandHistory);
  if (currentPage.value) {
    const url = currentUrl.value, label = displayUrl(url);
    return [
      { kind: { type: "open", url }, title: currentTab.value?.title || label, detail: label,
        icon: "globe", action: "", key: "current-page" },
      { kind: { type: "search", query: label }, title: label, detail: "",
        icon: "search", action: "", key: "search-address" },
    ];
  }
  const editing = b.commandMode === "edit" && typed.value === currentUrl.value;
  const results = rankCommands(typed.value, { state: b.state, recent: b.recent, history: b.commandHistory, suggestions: b.suggestions, editingCurrent: editing });
  const ranked = b.inPrivate ? results.filter(({ kind }) => kind.type !== "action" ||
    !["pin", "unpin", "favorite", "new-space", "settings", "history-open"].includes(kind.id)) : results;
  const match = completion.value;
  if (!match || !typed.value.trim()) return ranked;
  const top: CommandRow = { kind: { type: "open", url: match.url }, title: displayUrl(match.url), detail: "", icon: "globe", action: "Open", key: `completion:${match.url}` };
  const next = ranked.filter((row) => row.title !== top.title && !(row.kind.type === "open" && row.kind.url === match.url));
  const existing = b.state.tabs.find((tab) => tab.url.replace(/\/$/, "") === match.url.replace(/\/$/, "") && tab.id !== (b.commandTabId ?? b.state.activeTab));
  if (existing) next.unshift({ kind: { type: "switchTo", id: existing.id }, title: existing.title, detail: displayUrl(match.url), icon: "globe", action: "Switch to Tab", key: `switch:${existing.id}` });
  return [top, ...next].slice(0, 8);
});
function domain(site: SiteSearch) { return site.home.replace(/^https?:\/\//, "").split(".").slice(-2).join("."); }
function refreshRemote() {
  clearTimeout(suggestTimer);
  if (b.inPrivate) return;
  const query = scope.value && !typed.value.trim() ? domain(scope.value) : typed.value;
  b.searchCommandHistory(query);
  const suggest = suggestionQuery(typed.value);
  if (suggest && b.settings.searchSuggestions && b.settings.searchEngine === "google") suggestTimer = setTimeout(() => b.suggest(suggest), 90);
  else b.suggestions = [];
}
function onInput(event: Event) {
  const input = event.target as HTMLInputElement;
  const text = input.value;
  const previousMatch = completion.value;
  const deleting = (event as InputEvent).inputType?.startsWith("delete") === true;
  const caretAtEnd = input.selectionStart === text.length && input.selectionEnd === text.length;
  const allowed = !scope.value && completionAllowed(text, typed.value + suffix.value, typed.value, deleting, caretAtEnd, composing.value);
  typed.value = text;
  completion.value = allowed ? nextCompletion(previousMatch, foundCompletion.value, text) : undefined;
  selected.value = 0;
  refreshRemote();
}
function acceptCompletion() {
  if (!completion.value) return;
  typed.value = completion.value.text;
  completion.value = nextCompletion(completion.value, completion.value, typed.value);
}
function enterScope(site: SiteSearch) {
  typedBeforeScope = typed.value;
  scope.value = site;
  typed.value = "";
  completion.value = undefined;
  selected.value = 0;
  refreshRemote();
  nextTick(() => field.value?.focus());
}
function leaveScope() {
  scope.value = undefined;
  typed.value = typedBeforeScope;
  completion.value = undefined;
  selected.value = 0;
  refreshRemote();
  nextTick(() => {
    const end = typed.value.length;
    field.value?.setSelectionRange(end, end);
  });
}
function step(delta: number) {
  if (!results.value.length) return;
  selected.value = (selected.value + delta + results.value.length) % results.value.length;
}
function runAction(id: string) {
  const active = b.peek ?? b.active;
  if (id === "settings") { b.openSettings(); return; }
  if (id === "history-open") { b.openHistory(); return; }
  if (id === "downloads") {
    b.commandOpen = false;
    b.toggleDownloads(true);
    return;
  }
  if (id === "find") {
    if (!active || active.url === "era://newtab" || isSettingsUrl(active.url) || isHistoryUrl(active.url)) {
      b.error = b.t("此页面不支持页内查找");
      b.commandOpen = false;
      return;
    }
    b.commandOpen = false;
    b.openFind();
    return;
  }
  if (id === "pin" || id === "unpin") b.send({ type: "pin", id: active?.id });
  else if (id === "mute" || id === "unmute") b.toggleMute(active);
  else if (id === "zoom-in") b.zoom("in");
  else if (id === "zoom-out") b.zoom("out");
  else if (id === "zoom-reset") b.zoom("reset");
  else if (id === "favorite" && active) b.send({ type: "favoriteTab", id: active.id });
  else if (id === "separate") b.send({ type: "unsplit" });
  else if (id === "split") {
    const partner = commandContext(b.state, b.recent).splitPartner;
    if (partner && active) b.send({ type: "split", id: active.id, other: partner.id });
  } else if (id === "close-others") b.send({ type: "closeOthers" });
  else if (id === "close-below") b.send({ type: "closeBelow" });
  else if (id === "reopen") b.send({ type: "restore" });
  else if (id === "new-space") {
    b.openSpaceCreation();
  } else if (id.startsWith("space:")) b.send({ type: "space", id: id.slice(6) });
  else if (id.startsWith("move:") && active) b.send({ type: "move", id: active.id, spaceId: id.slice(5) });
  b.commandOpen = false;
}
function open(url: string) {
  const localFromPeek = url.startsWith("file:") && b.peek && !b.commandTabId;
  if (b.commandMode === "edit" && !localFromPeek) b.send({ type: "navigate", url, id: b.commandTabId });
  else b.send({ type: "new", url });
  b.commandOpen = false;
}
function run(index = selected.value) {
  const item = results.value[index];
  if (!item || (currentPage.value && index === 0)) {
    if (b.commandMode === "edit" && typed.value === currentUrl.value) b.send({ type: "reload", id: b.commandTabId });
    b.commandOpen = false;
    return;
  }
  const kind = item.kind;
  try {
    if (kind.type === "open" || kind.type === "history" || kind.type === "searchOn") open(kind.url);
    else if (kind.type === "search" || kind.type === "suggestion") open(searchUrl(kind.query, b.settings));
    else if (kind.type === "switchTo" || kind.type === "bookmark") { b.send({ type: "activate", id: kind.id }); b.commandOpen = false; }
    else if (kind.type === "action") runAction(kind.id);
  } catch (error) { b.error = String(error); }
}
const rowUrls = computed(() => results.value.map((item) => {
  const kind = item.kind;
  if (kind.type === "open" || kind.type === "history" || kind.type === "searchOn") return kind.url;
  if (kind.type === "switchTo") return b.state.tabs.find((tab) => tab.id === kind.id)?.url || "";
  if (kind.type === "bookmark") return b.savedBookmarks.get(kind.id)?.url || "";
  return "";
}));
function point(event: PointerEvent, index: number) {
  if (!pointer) { pointer = { x: event.clientX, y: event.clientY }; return; }
  if (event.clientX !== pointer.x || event.clientY !== pointer.y) selected.value = index;
}
function key(event: KeyboardEvent) {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") { event.preventDefault(); step(event.key === "ArrowDown" ? 1 : -1); }
  if (event.key === "Enter") { event.preventDefault(); run(); }
  if (event.key === "Escape") {
    event.preventDefault();
    if (scope.value) leaveScope();
    else if (suffix.value) completion.value = undefined;
    else b.commandOpen = false;
  }
  if (event.key === "Tab") {
    event.preventDefault();
    if (event.shiftKey) step(-1);
    else if (hinted.value) enterScope(hinted.value);
    else if (suffix.value) acceptCompletion();
    else step(1);
  }
  if (event.key === "ArrowRight" && suffix.value && field.value?.selectionStart === typed.value.length) acceptCompletion();
  if (event.key === "Backspace" && scope.value && !typed.value) { event.preventDefault(); leaveScope(); }
}
watch([typed, scope, () => b.commandHistory], () => {
  if (scope.value || !completion.value) return;
  completion.value = nextCompletion(completion.value, foundCompletion.value, typed.value);
});
watch(() => b.historyVersion, () => { if (b.commandOpen) refreshRemote(); });
watch(selected, async () => {
  await nextTick();
  panel.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
});
watch(() => b.commandOpen, async (open) => {
  if (open) {
    previous = document.activeElement as HTMLElement;
    scope.value = undefined;
    completion.value = undefined;
    pointer = undefined;
    typed.value = b.commandMode === "edit" && currentUrl.value !== "era://newtab" ? currentUrl.value : "";
    selected.value = 0;
    refreshRemote();
    await nextTick();
    field.value?.focus({ preventScroll: true });
    field.value?.select();
  } else {
    b.resetCommandHistory();
    clearTimeout(suggestTimer);
    previous?.focus();
  }
});
function dismissOutside(event: PointerEvent) {
  if (b.commandOpen && panel.value && event.target instanceof Node && !panel.value.contains(event.target)) {
    if (event.target instanceof Element && event.target.closest(".command-scrim")) event.preventDefault();
    b.commandOpen = false;
  }
}
onMounted(() => document.addEventListener("pointerdown", dismissOutside, true));
onBeforeUnmount(() => {
  b.resetCommandHistory();
  clearTimeout(suggestTimer);
  document.removeEventListener("pointerdown", dismissOutside, true);
});
</script>
<template>
  <Teleport to="body" :disabled="!editingAddress">
  <Transition :name="editingAddress ? 'address-panel' : 'panel'" :css="b.animationOn('command')"
    ><div
      v-if="b.commandOpen"
      class="command-scrim"
      :class="{ 'edit-command': editingAddress }"
      :style="editStyle"
      data-presented="true"
      @pointerdown.self="b.commandOpen = false"
      @keydown="key"
    >
      <section ref="panel" class="command-panel" role="dialog" aria-modal="true" :aria-label="b.t('搜索或输入地址')">
        <div class="command-input">
          <Favicon v-if="currentPage && !b.inPrivate" :url="currentUrl" :favicon="currentTab?.favicon" />
          <Icon v-else-if="!scope" :name="b.inPrivate ? 'shield' : 'search'" :size="18" />
          <span v-if="scope" class="command-chip">{{ scope.name }}</span>
          <span class="command-field">
            <span class="command-ghost" aria-hidden="true">{{ typed }}<span>{{ suffix }}</span></span>
            <input
              ref="field"
              :value="typed"
              role="combobox"
              :aria-label="b.t('搜索或输入地址')"
              aria-controls="command-results"
              :aria-activedescendant="results.length ? `command-${selected}` : undefined"
              :aria-expanded="results.length > 0"
              :placeholder="scope ? `Search ${scope.name}` : b.t('搜索或输入地址')"
              autocomplete="off"
              spellcheck="false"
              @input="onInput"
              @compositionstart="composing = true"
              @compositionend="composing = false"
            />
          </span>
          <span v-if="hinted" class="command-hint">Search {{ hinted.name }} <kbd>Tab</kbd></span>
          <button v-else-if="editingAddress" type="button" class="icon-button command-close"
            :aria-label="b.t('关闭')" data-tooltip="Esc" @click="b.commandOpen = false">
            <Icon name="close" :size="17" />
          </button>
          <kbd v-else>Esc</kbd>
        </div>
        <div id="command-results" class="command-results" role="listbox" :style="{ '--result-count': results.length }">
          <div
            v-for="(item, index) in results"
            :id="`command-${index}`"
            :key="item.key"
            class="command-result"
            :class="{ chosen: index === selected }"
            role="option"
            :aria-selected="index === selected"
            @pointermove="point($event, index)"
            @click="run(index)"
          >
            <SpaceGlyph v-if="item.glyph" :icon="item.glyph" :size="16" /><Favicon v-else-if="rowUrls[index]" :url="rowUrls[index]" :favicon="currentPage ? currentTab?.favicon : undefined" /><Icon v-else :name="item.icon" :size="18" />
            <span class="result-title">{{ item.kind.type === 'action' && item.kind.id === 'history-open' ? b.t(item.title) : item.title }}</span>
            <span class="result-detail">{{ item.kind.type === 'note' ? b.t(item.detail) : item.detail }}</span>
            <span v-if="index === selected && item.action" class="result-action">{{ item.action }} <kbd>↵</kbd></span>
          </div>
        </div>
        <div v-if="b.error" class="inline-error">{{ b.message(b.error) }}</div>
      </section>
    </div></Transition
  >
  </Teleport>
</template>
