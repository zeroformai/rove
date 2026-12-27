<script setup lang="ts">
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";
import SpaceGlyph from "../common/SpaceGlyph.vue";

const b = useBrowser();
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
      :title="b.shortcutTitle(b.t('全部标签页'), 'desk')"
      :aria-label="b.t('全部标签页')"
      @click="b.deskOpen = true"
    ><Icon name="grid" :size="14" /></button>
  </footer>
</template>

<style scoped>
.workspace-switcher { position: relative; }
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
