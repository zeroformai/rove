<script setup lang="ts">
import { onBeforeUnmount, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import { useNavigationPress } from "../../lib/navigation-press";
import ExtensionIcon from "./ExtensionIcon.vue";

const b = useBrowser();
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const pressIcon = useNavigationPress(reducedMotion);
const animations = new Set<Animation>();
const motionOff = () => b.settings.reduceMotion || !b.animationOn("extensions");
function finishIfReduced() {
  if (reducedMotion.matches || motionOff()) {
    for (const animation of animations) animation.finish();
  }
}
watch(motionOff, finishIfReduced);
reducedMotion.addEventListener("change", finishIfReduced);
onBeforeUnmount(() => {
  reducedMotion.removeEventListener("change", finishIfReduced);
  for (const animation of animations) animation.cancel();
});
function play(animation: Animation, done?: () => void) {
  animations.add(animation);
  const finish = () => {
    animations.delete(animation);
    done?.();
  };
  void animation.finished.then(finish, finish);
}

function enter(button: Element) {
  if (reducedMotion.matches || motionOff()) return;
  play(button.firstElementChild!.animate([
    { opacity: 0, transform: "scale(.45)", easing: "cubic-bezier(.2,.75,.3,1)" },
    { opacity: 1, transform: "scale(1.14)", offset: .55, easing: "ease-in-out" },
    { transform: "scale(.97)", offset: .82, easing: "ease-out" },
    { opacity: 1, transform: "none" },
  ], { duration: 280 }));
}

function leave(button: Element, done: () => void) {
  if (reducedMotion.matches || motionOff() || !button.clientWidth) return done();
  button.setAttribute("inert", "");
  for (const animation of button.getAnimations({ subtree: true })) animation.cancel();
  // Keep the slot until the icon disappears, then let flex close the gap.
  const width = `${button.getBoundingClientRect().width}px`;
  play(button.animate([
    { opacity: 1, scale: 1, width, easing: "ease-in" },
    { opacity: 0, scale: .4, width, offset: .4, easing: "cubic-bezier(.23,1,.32,1)" },
    { opacity: 0, scale: .4, width: "0px" },
  ], { duration: 300, fill: "forwards" }), done);
}
</script>

<template>
  <!-- Mount with the initial inventory so restored pins don't replay the entrance. -->
  <TransitionGroup v-if="!b.onboardingOpen && b.extensions.items" tag="div" class="pinned-extensions"
    :css="false" @enter="enter" @leave="leave" @click.capture="pressIcon"
    role="group" :aria-label="b.t('已固定的扩展')" data-window-control>
    <button v-for="item in b.pinnedExtensions" :key="item.id" type="button" class="icon-button pinned-extension"
      :aria-label="item.name"
      :data-tooltip="item.name + (!item.enabled ? ' · ' + b.t('已停用') : !item.hasPage ? ' · ' + b.t('此扩展没有可打开的页面') : '')"
      :disabled="!item.enabled || !item.hasPage" aria-haspopup="dialog"
      :aria-expanded="b.extensionMenuAnchor?.extensionId === item.id"
      @click="b.toggleExtensionMenu($event.currentTarget as HTMLElement, b.active?.id, item.id)">
      <ExtensionIcon :src="item.icon" :size="16" />
    </button>
  </TransitionGroup>
</template>
