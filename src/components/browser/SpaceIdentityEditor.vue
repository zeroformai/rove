<script setup lang="ts">
import { computed, onBeforeUnmount, ref, useId, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";
import {
  SPACE_ICONS,
  cleanEmoji,
  clearsEmoji,
  fieldState,
  normalized,
  searchEmoji,
  searchSpaceIcons,
  toggled,
} from "../../lib/space-icon";

const b = useBrowser();
const name = defineModel<string>("name", { required: true });
const props = defineProps<{ placeholder?: string; sidebarEditor?: boolean }>();
const icon = defineModel<string | undefined>("icon");
const picking = defineModel<boolean>("picking", { default: false });
const fieldId = `space-name-${useId()}`;
const pickerId = `${fieldId}-icons`;
const field = ref(cleanEmoji(icon.value) ?? "");
const shown = ref<string | undefined>(cleanEmoji(icon.value));
const query = ref<string>();
const composing = ref(false);
const trigger = ref<HTMLButtonElement>();
const layer = ref<HTMLElement>();
const panel = ref<HTMLElement>();
const search = ref<HTMLInputElement>();
const presets = computed(() => query.value ? searchSpaceIcons(query.value, b.t) : SPACE_ICONS);
const results = computed(() => query.value ? searchEmoji(query.value).slice(0, 64 - presets.value.length) : []);

function syncField(value: string | undefined) {
  const emoji = cleanEmoji(value);
  field.value = emoji ?? "";
  shown.value = emoji;
  query.value = undefined;
}
function toggle() {
  if (!picking.value) syncField(icon.value);
  picking.value = !picking.value;
}
function closePicker() {
  picking.value = false;
  trigger.value?.focus({ preventScroll: true });
}
function choose(next?: string, close = !next) {
  icon.value = next;
  if (close) closePicker();
  syncField(next);
}

// Measure the stationary layer, not the surface that scales during the transition.
function positionPicker() {
  const box = layer.value;
  const button = trigger.value;
  const surface = panel.value;
  if (!box || !button || !surface) return;
  const anchor = button.getBoundingClientRect();
  const center = anchor.left + anchor.width / 2;
  const margin = 12, gap = 16;
  const titlebar = document.querySelector(".titlebar")?.getBoundingClientRect().bottom ?? 0;
  const width = box.offsetWidth;
  const left = Math.max(margin, Math.min(center - 28, innerWidth - width - margin));
  const below = innerHeight - anchor.bottom - gap - margin;
  const above = anchor.top - gap - margin - titlebar;
  // Keep the same side while search results change the number of rows.
  const fullHeight = 278; // Search, six rows of icons and panel padding.
  const flip = below < fullHeight && above > below;
  box.style.left = left + "px";
  box.style.top = flip ? "auto" : anchor.bottom + gap + "px";
  box.style.bottom = flip ? innerHeight - anchor.top + gap + "px" : "auto";
  box.style.maxHeight = Math.max(0, flip ? above : below) + "px";
  box.style.setProperty("--bubble-tip", Math.max(18, Math.min(center - left, width - 18)) + "px");
  surface.classList.toggle("bubble-below", !flip);
  if (props.sidebarEditor && b.native) {
    const { x, y, width, height } = box.getBoundingClientRect();
    const rect = b.spaceIconRect;
    if (rect && rect.x === x && rect.y === y && rect.width === width && rect.height === height) return;
    const radius = parseFloat(getComputedStyle(surface).borderTopLeftRadius);
    b.spaceIconRect = { x, y, width, height, corners: [radius, radius, radius, radius] };
  }
}

function outside(event: Event) {
  const target = event.target;
  if (target instanceof Node && (layer.value?.contains(target) || trigger.value?.contains(target))) return;
  picking.value = false;
}
function leave(element: Element) {
  (element as HTMLElement).inert = true;
}
function clearCutout() {
  if (props.sidebarEditor && b.native) b.spaceIconRect = undefined;
}
watch(picking, (open, _, cleanup) => {
  if (!open || !layer.value || !trigger.value) return;
  positionPicker();
  search.value?.focus({ preventScroll: true });
  const observer = new ResizeObserver(positionPicker);
  observer.observe(layer.value);
  observer.observe(trigger.value.parentElement!);
  // The track animates its width independently of the form at narrow breakpoints.
  const track = trigger.value.closest(".sidebar-track");
  if (track) observer.observe(track);
  window.addEventListener("resize", positionPicker);
  document.addEventListener("scroll", outside, true);
  document.addEventListener("pointerdown", outside, true);
  document.addEventListener("focusin", outside, true);
  cleanup(() => {
    observer.disconnect();
    window.removeEventListener("resize", positionPicker);
    document.removeEventListener("scroll", outside, true);
    document.removeEventListener("pointerdown", outside, true);
    document.removeEventListener("focusin", outside, true);
  });
}, { flush: "post" });
onBeforeUnmount(clearCutout);

function onInput(event: Event) {
  if (composing.value) return;
  const text = (event.target as HTMLInputElement).value;
  const state = fieldState(text, shown.value);
  if (state.type === "empty") {
    const wasEmoji = shown.value !== undefined;
    shown.value = undefined;
    query.value = undefined;
    field.value = "";
    if (wasEmoji && clearsEmoji("", icon.value)) choose(undefined);
    return;
  }
  if (state.type === "emoji") {
    choose(state.emoji);
    return;
  }
  field.value = state.text;
  shown.value = undefined;
  query.value = normalized(state.text) ? state.text : undefined;
}
function onEnter(event: KeyboardEvent) {
  if (event.isComposing) return;
  event.preventDefault();
  if (!query.value) return;
  if (presets.value.length) choose(presets.value[0]!.id, true);
  else if (results.value.length) choose(results.value[0]!.emoji);
}
function onEsc(event: KeyboardEvent) {
  if (event.isComposing) return;
  event.preventDefault();
  event.stopPropagation();
  if (query.value) syncField(icon.value);
  else closePicker();
}
</script>
<template>
  <div class="space-identity">
    <label :for="fieldId">{{ b.t('工作区名称') }}</label>
    <div class="space-name-input">
      <button
        type="button"
        ref="trigger"
        class="space-icon-trigger"
        aria-haspopup="dialog"
        :aria-expanded="picking"
        :aria-controls="pickerId"
        :aria-label="b.t('选择图标')"
        :data-tooltip="b.t('选择图标')"
        @click="toggle"
      >
        <SpaceGlyph v-if="icon" :icon="icon" :size="20" />
        <svg v-else viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
          <circle cx="8" cy="8" r="5.2" stroke-dasharray="2.2 1.8" />
        </svg>
      </button>
      <input
        :id="fieldId"
        v-model="name"
        :placeholder="placeholder"
        :aria-label="b.t('工作区名称')"
        maxlength="40"
        autocomplete="off"
      />
    </div>
    <Teleport to="body">
      <Transition name="bubble" :css="b.animationOn('spaceIcons')" @before-leave="leave" @after-leave="clearCutout">
        <div v-if="picking" ref="layer" class="space-icon-layer" @wheel.stop @keydown.esc="onEsc">
          <section
            :id="pickerId"
            ref="panel"
            class="icon-picker anchored-bubble bubble-surface"
            role="dialog"
            :aria-label="b.t('选择图标')"
          >
            <div class="icon-search">
              <Icon name="search" :size="14" />
              <input
                ref="search"
                :value="field"
                type="text"
                :aria-label="b.t('搜索图标或输入表情')"
                :placeholder="b.t('搜索图标或输入表情')"
                autocomplete="off"
                spellcheck="false"
                @input="onInput"
                @compositionstart="composing = true"
                @compositionend="composing = false; onInput($event)"
                @keydown.enter="onEnter"
              />
            </div>
            <div class="icon-grid" role="group" :aria-label="query ? b.t('图标搜索结果') : b.t('图标')">
              <p v-if="!presets.length && !results.length" class="icon-empty">{{ b.t('没有找到图标') }}</p>
              <button v-if="!query" type="button" :data-tooltip="b.t('无图标')" :aria-label="b.t('无图标')" :aria-pressed="!icon" @click="choose(undefined)">
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
                  <circle cx="8" cy="8" r="5.2" stroke-dasharray="2.2 1.8" />
                </svg>
              </button>
              <button
                v-for="item in presets"
                :key="item.id"
                type="button"
                :data-tooltip="b.t(item.label)"
                :aria-label="b.t(item.label)"
                :aria-pressed="icon === item.id"
                @click="choose(toggled(item.id, icon), true)"
              >
                <SpaceGlyph :icon="item.id" :size="24" />
              </button>
              <button
                v-for="entry in results"
                :key="entry.emoji"
                type="button"
                :data-tooltip="entry.name"
                :aria-label="entry.name"
                @click="choose(entry.emoji)"
              >
                <SpaceGlyph :icon="entry.emoji" :size="20" />
              </button>
            </div>
          </section>
        </div>
      </Transition>
    </Teleport>
  </div>
</template>
