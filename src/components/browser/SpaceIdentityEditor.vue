<script setup lang="ts">
import { computed, ref } from "vue";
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
defineProps<{ placeholder?: string }>();
const icon = defineModel<string | undefined>("icon");
const picking = defineModel<boolean>("picking", { default: false });
const fieldId = `space-name-${Math.random().toString(36).slice(2, 8)}`;
const pickerId = `${fieldId}-icons`;
const field = ref(cleanEmoji(icon.value) ?? "");
const shown = ref<string | undefined>(cleanEmoji(icon.value));
const query = ref<string>();
const composing = ref(false);
// Defer the grid until first use, then keep it mounted for the collapse transition.
const hasOpened = ref(false);
const presets = computed(() => query.value ? searchSpaceIcons(query.value, b.t) : SPACE_ICONS);
const results = computed(() => query.value ? searchEmoji(query.value).slice(0, 64 - presets.value.length) : []);

function syncField(value: string | undefined) {
  const emoji = cleanEmoji(value);
  field.value = emoji ?? "";
  shown.value = emoji;
  query.value = undefined;
}
function toggle() {
  if (!picking.value) {
    hasOpened.value = true;
    syncField(icon.value);
  }
  picking.value = !picking.value;
}
function choose(next?: string, close = !next) {
  icon.value = next;
  if (close) picking.value = false;
  syncField(next);
}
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
  event.preventDefault();
  if (!query.value) return;
  if (presets.value.length) choose(presets.value[0]!.id, true);
  else if (results.value.length) choose(results.value[0]!.emoji);
}
function onEsc(event: KeyboardEvent) {
  if (!query.value) return;
  event.preventDefault();
  event.stopPropagation();
  syncField(icon.value);
}
</script>
<template>
  <div class="space-identity">
    <label :for="fieldId">{{ b.t('工作区名称') }}</label>
    <div class="space-name-input">
      <button
        type="button"
        class="space-icon-trigger"
        :aria-expanded="picking"
        :aria-controls="pickerId"
        :aria-label="b.t('选择图标')"
        :title="b.t('选择图标')"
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
    <div :id="pickerId" class="icon-picker-fold" :inert="!picking" :aria-hidden="!picking">
      <div v-if="hasOpened" class="icon-picker">
        <div class="icon-grid" :class="{ 'icon-results': query }" role="group" :aria-label="query ? b.t('图标搜索结果') : b.t('图标')">
          <p v-if="!presets.length && !results.length" class="icon-empty">{{ b.t('没有找到图标') }}</p>
          <button v-if="!query" type="button" :title="b.t('无图标')" :aria-label="b.t('无图标')" :aria-pressed="!icon" @click="choose(undefined)">
            <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
              <circle cx="8" cy="8" r="5.2" stroke-dasharray="2.2 1.8" />
            </svg>
          </button>
          <button
            v-for="item in presets"
            :key="item.id"
            type="button"
            :title="b.t(item.label)"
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
            :title="entry.name"
            :aria-label="entry.name"
            @click="choose(entry.emoji)"
          >
            <SpaceGlyph :icon="entry.emoji" :size="20" />
          </button>
        </div>
        <div class="icon-search">
          <Icon name="search" :size="14" />
          <input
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
            @keydown.esc="onEsc"
          />
        </div>
      </div>
    </div>
  </div>
</template>
