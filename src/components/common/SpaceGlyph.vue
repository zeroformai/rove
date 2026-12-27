<script lang="ts">
import { computed, defineAsyncComponent } from "vue";
import { cleanEmoji, isSpacePreset, SPACE_ICONS } from "../../lib/space-icon";
import { useBrowser } from "../../stores/browser";

const presets = new Map(SPACE_ICONS.map(({ id, color }) => [id, {
  color,
  component: defineAsyncComponent(async () => (await import("./kubai-icons")).icons[id]),
}]));
</script>

<script setup lang="ts">
const b = useBrowser();
const props = defineProps<{ icon: string; size?: number }>();
const preset = computed(() => {
  const id = props.icon.trim();
  return isSpacePreset(id) ? presets.get(id) : undefined;
});
const emoji = computed(() => cleanEmoji(props.icon));
const side = computed(() => props.size || 16);
</script>

<template>
  <component
    v-if="preset"
    :is="preset.component"
    class="space-glyph"
    :size="side"
    :color="preset.color"
    :trigger="b.settings.reduceMotion || !b.animationOn('spaceIcons') ? 'none' : 'parent'"
  />
  <span
    v-else-if="emoji"
    class="space-glyph space-emoji"
    :style="{ width: side + 'px', height: side + 'px', '--glyph': side + 'px' }"
    >{{ emoji }}</span
  >
</template>
