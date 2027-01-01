<script setup lang="ts">
// A port of Zigzag's Window/FindBar.swift (Copyright 2026 Zigao Wang,
// Apache-2.0), adapted to WebView2's own Find API and the floating trusted
// layer. WebView2 reports matches, so this component only owns the field,
// the counter, stepping, closing, and the entrance/exit motion.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import { findMatchLabel, normalizeFindQuery, type FindPane } from "../../lib/find";
import Icon from "../common/Icon.vue";
const b = useBrowser();
const field = ref<HTMLInputElement>();
const typed = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;
const label = computed(() =>
  b.t(findMatchLabel(b.findCount, b.findActive, Boolean(b.findQuery.trim()))),
);
const panes: FindPane[] = ["left", "right"];
const hasMatches = computed(() => b.findBoth
  ? (b.findResults[b.findStepPane]?.count ?? 0) > 0 : b.findCount > 0);
function paneLabel(pane: FindPane) {
  const result = b.findResults[pane];
  const count = result ? (result.count ? result.active + " / " + result.count : "0") : (b.findQuery ? "…" : "0");
  return b.t(pane === "left" ? "左 {count}" : "右 {count}", { count });
}
function toggleBoth() {
  clearTimeout(timer);
  b.setFindBoth(!b.findBoth, typed.value);
  field.value?.focus();
}
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
const calm = ref(b.settings.reduceMotion || reducedMotion.matches);
function syncCalm() {
  calm.value = b.settings.reduceMotion || reducedMotion.matches;
}
watch(() => b.settings.reduceMotion, syncCalm);
onMounted(() => reducedMotion.addEventListener("change", syncCalm));
onBeforeUnmount(() => reducedMotion.removeEventListener("change", syncCalm));
// The pill settles in from its top-right corner over 160ms and leaves in
// 120ms; Reduce Motion keeps only an 80ms fade, as elsewhere in Rove. The
// explicit duration lets Vue unmount the outer box even though the visible
// animation lives on the inner surface.
const motion = computed(() => (calm.value ? 80 : { enter: 160, leave: 120 }));
watch(() => b.findOpen, open => { if (!open) clearTimeout(timer); });
watch(
  () => [b.findOpen, b.findTicket, b.findFocusTicket] as const,
  async ([open]) => {
    if (!open) return;
    typed.value = b.findQuery;
    await nextTick();
    field.value?.focus();
    field.value?.select();
  },
  { immediate: true },
);
function changed(event: Event) {
  typed.value = (event.target as HTMLInputElement).value;
  clearTimeout(timer);
  // Zigzag searches on every edit; a short quiet window keeps a fast typist
  // from starting one WebView2 find session per key.
  timer = setTimeout(() => b.setFindQuery(normalizeFindQuery(typed.value)), 60);
}
function commit() {
  clearTimeout(timer);
  const next = normalizeFindQuery(typed.value);
  // Sending the same term would start a fresh session and reset the active
  // match; only a changed term needs a new search.
  if (next !== b.findQuery) b.setFindQuery(next);
}
function key(event: KeyboardEvent) {
  if (event.key === "Enter") {
    event.preventDefault();
    commit();
    b.findStep(event.shiftKey);
  } else if (event.key === "Escape") {
    event.preventDefault();
    clearTimeout(timer);
    b.closeFind();
  }
}
onBeforeUnmount(() => clearTimeout(timer));
</script>
<template>
  <Transition name="find" :css="b.animationOn('find')" :duration="motion">
    <div
      v-if="b.findOpen"
      class="find-bar"
      :class="{ 'find-bar-split': b.findCanSearchBoth }"
      role="search"
      :aria-label="b.t('页内查找')"
      data-find-bar=""
    >
      <div class="find-bar-surface">
        <Icon class="find-icon" name="search" :size="14" />
        <input
          ref="field"
          :value="typed"
          type="text"
          :placeholder="b.t('在页面中查找')"
          :aria-label="b.t('查找内容')"
          autocomplete="off"
          spellcheck="false"
          @input="changed"
          @keydown="key"
        />
        <button
          v-if="b.findCanSearchBoth"
          type="button"
          class="find-scope"
          :aria-pressed="b.findBoth"
          :data-tooltip="b.t('同时查找左右网页')"
          @click="toggleBoth"
        >{{ b.t('两侧') }}</button>
        <div v-if="b.findBoth" class="find-panes" role="group" :aria-label="b.t('选择匹配所在窗格')">
          <button v-for="pane in panes" :key="pane" type="button" class="find-scope"
            :aria-pressed="b.findStepPane === pane" :disabled="!b.findResults[pane]?.count"
            @click="b.findSelectedPane = pane">{{ paneLabel(pane) }}</button>
        </div>
        <span v-else-if="label" class="find-count" role="status">{{ label }}</span>
        <button
          class="find-button"
          type="button"
          :data-tooltip="b.t('上一个匹配 (Shift+Enter)')"
          :aria-label="b.t('上一个匹配')"
          :disabled="!hasMatches"
          @click="b.findStep(true)"
        >
          <Icon name="chevronUp" :size="12" />
        </button>
        <button
          class="find-button"
          type="button"
          :data-tooltip="b.t('下一个匹配 (Enter)')"
          :aria-label="b.t('下一个匹配')"
          :disabled="!hasMatches"
          @click="b.findStep(false)"
        >
          <Icon name="chevronDown" :size="12" />
        </button>
        <button
          class="find-button find-done"
          type="button"
          :data-tooltip="b.t('关闭查找 (Esc)')"
          :aria-label="b.t('关闭查找')"
          @click="b.closeFind()"
        >
          <Icon name="close" :size="12" />
        </button>
      </div>
    </div>
  </Transition>
</template>
