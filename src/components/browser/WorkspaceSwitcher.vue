<script setup lang="ts">
import { ref, useId, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";

const b = useBrowser();
const openingId = useId();
const libraryButton = ref<HTMLButtonElement>();
watch(() => b.libraryOpen, open => {
  if (!open && !b.overlay && !b.spaceFormOpen && !b.state.sidebarCollapsed && !b.downloadsOpen)
    libraryButton.value?.focus({ preventScroll: true });
}, { flush: "post" });
const treasures = ref<SVGGElement>();

function tiltTreasures(event: PointerEvent) {
  const group = treasures.value;
  if (!group || event.pointerType === "touch" || group.getAnimations({ subtree: true }).length) return;
  if (!b.animationOn("hover") || b.settings.reduceMotion || matchMedia("(prefers-reduced-motion: reduce)").matches) return;

  group.querySelectorAll("path").forEach((piece) => {
    const star = piece.classList.contains("treasure-star");
    piece.animate([
      { transform: "translateY(0) rotate(0deg)" },
      { transform: star ? "translateY(-4.5px) rotate(42deg)" : "rotate(30deg)" },
    ], {
      duration: 380, delay: star ? 0 : 60,
      iterations: 2, direction: "alternate", easing: "cubic-bezier(.4, 0, .25, 1)",
    });
  });
}
</script>

<template>
  <footer class="workspace-switcher">
    <div v-if="!b.inPrivate && b.settings.workspaceNumberHints && b.workspaceHints && !b.overlay && !b.tabSwitcher && !b.quitOpen"
      class="workspace-hints" aria-hidden="true">
      <span v-for="(space, index) in b.state.spaces.slice(0, 9)" :key="space.id"
        class="workspace-hint" :class="{ 'is-current': space.id === b.state.activeSpace }" :data-space-id="space.id">
        <SpaceGlyph v-if="space.icon" :icon="space.icon" :size="15" />
        <Icon v-else name="spaces" :size="15" />
        <kbd>{{ index + 1 }}</kbd>
      </span>
    </div>
    <button
      class="icon-button sidebar-action"
      ref="libraryButton"
      :data-tooltip="b.t('资料库')"
      :aria-label="b.t('资料库')"
      @pointerenter="tiltTreasures"
      :aria-expanded="b.libraryOpen"
      @click="b.libraryOpen = true"
    >
      <svg width="18" height="18" viewBox="0 0 36 36" fill="currentColor" overflow="visible" aria-hidden="true">
        <path fill-rule="evenodd" d="M8 17h22a2 2 0 0 1 2 2v10a6 6 0 0 1-6 6H12a6 6 0 0 1-6-6V19a2 2 0 0 1 2-2Zm8 2.5a2 2 0 0 0 0 4h7a2 2 0 0 0 0-4Z" />
        <defs>
          <clipPath :id="openingId" clipPathUnits="userSpaceOnUse">
            <rect y="-16" width="36" height="31" />
          </clipPath>
        </defs>
        <g ref="treasures" class="treasures" :clip-path="`url(#${openingId})`" pointer-events="none">
          <path class="treasure-star" d="M11 5a1.4 1.4 0 0 1 2.7 0l1.5 4.1 4.6 1.2a1.4 1.4 0 0 1 .3 2.6L16 15l-2.3 4a1.4 1.4 0 0 1-2.7 0l-3-4-3.4-2a1.4 1.4 0 0 1 .3-2.6l4.6-1.3Z" />
          <circle cx="21" cy="3" r="2" />
          <path d="M24 7a1.2 1.2 0 0 1 1.8-1l5 3a1.2 1.2 0 0 1 0 2l-5 3a1.2 1.2 0 0 1-1.8-1Z" />
        </g>
      </svg>
    </button>
    <div v-if="!b.inPrivate && b.state.spaces.length > 1" class="space-indicators"
      role="radiogroup" :aria-label="b.t('工作区切换')">
      <label v-for="space in b.state.spaces" :key="space.id" class="space-switch" :class="{ 'has-icon': space.icon }">
        <input class="space-dot"
          type="radio" name="active-space" :value="space.id" :checked="space.id === b.state.activeSpace"
          :data-tooltip="space.name" :aria-label="space.name" :disabled="b.spaceFormOpen"
          @change="b.send({ type: 'space', id: space.id })" />
        <SpaceGlyph v-if="space.icon" :icon="space.icon" :size="15" class="space-dot-icon" aria-hidden="true" />
      </label>
    </div>
    <button v-if="!b.inPrivate"
      class="icon-button sidebar-action"
      :data-tooltip="b.state.spaces.length >= 16 ? b.t('最多创建 16 个工作区') : b.t('新建 Space')"
      :aria-label="b.t('新建 Space')"
      :disabled="b.spaceFormOpen || b.state.spaces.length >= 16"
      @click="b.openSpaceCreation()"
    ><Icon name="plus" :size="14" stroke-width="1.5" /></button>
  </footer>
</template>

<style scoped>
.workspace-switcher { position: relative; }
.treasures > * {
  transform-box: fill-box;
  transform-origin: center;
}
.space-indicators {
  flex: 1;
  min-width: 0;
  display: flex;
  justify-content: center;
}
.space-switch {
  position: relative;
  flex: 0 1 33px;
  min-width: 0;
  height: 26px;
  display: flex;
  align-items: center;
  justify-content: center;
  container-type: inline-size;
}
.space-dot {
  appearance: none;
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--tertiary);
  border-radius: 6px;
  outline-offset: -1px;
}
.space-dot::before {
  content: "";
  width: min(8px, 60%);
  aspect-ratio: 1;
  border-radius: 50%;
  background: currentColor;
  opacity: .66;
}
.space-dot:checked::before,
.space-dot:enabled:is(:hover, :focus-visible)::before { opacity: 1; }
.space-dot:enabled:is(:hover, :focus-visible) { color: var(--ink); }
.space-switch.has-icon .space-dot::before { display: none; }
.space-dot-icon {
  width: 15px;
  height: 15px;
  max-width: 100%;
  pointer-events: none;
  opacity: .66;
}
.space-dot-icon.space-emoji { font-size: min(12px, 70cqw); }
.space-dot:checked + .space-dot-icon,
.space-dot:enabled:is(:hover, :focus-visible) + .space-dot-icon { opacity: 1; }
@media (prefers-reduced-motion: no-preference) {
  :root:not([data-reduce-motion="true"], [data-animations-off~="spaceSwitch"]) .space-dot::before,
  :root:not([data-reduce-motion="true"], [data-animations-off~="spaceSwitch"]) .space-dot-icon {
    transition: opacity var(--motion-selection) var(--ease-out);
  }
}
.workspace-hints {
  position: absolute;
  z-index: 2;
  bottom: 100%;
  inset-inline: 4px;
  display: flex;
  flex-wrap: wrap;
  gap: 2px;
  padding: 4px;
  border: 1px solid var(--separator);
  border-radius: 8px;
  background: var(--surface);
  box-shadow: 0 2px 6px var(--shadow);
  pointer-events: none;
}
.workspace-hint {
  position: relative;
  width: 22px;
  height: 24px;
  border-radius: 4px;
  display: grid;
  place-items: center;
}
.workspace-hint.is-current { background: var(--selected); }
.workspace-hint kbd {
  position: absolute;
  right: 0;
  bottom: -1px;
  min-width: 12px;
  text-align: center;
  border: 1px solid var(--separator);
  border-radius: 4px;
  background: var(--surface);
  font: inherit;
  font-size: 10px;
  font-weight: 600;
  line-height: 12px;
}
</style>
