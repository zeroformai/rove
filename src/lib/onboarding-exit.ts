import { computed, nextTick, ref, watch, type Ref } from "vue";
import { useBrowser } from "../stores/browser";

const glide = "cubic-bezier(.22, .82, .24, 1)";
const spring = "cubic-bezier(.26, 1.62, .38, 1)";

function enterBrowser(root: HTMLElement, slide: boolean, animations: Animation[]) {
  const stage = root.querySelector<HTMLElement>(".onboarding-stage");
  const content = stage?.querySelector<HTMLElement>(".onboarding");
  const page = root.querySelector<HTMLElement>(".page-area");
  const slot = page?.querySelector<HTMLElement>(".webview-slot");
  if (!stage || !content || !page || !slot) return;

  // Keep browser layout at its final size. Only the outgoing surface changes shape.
  const frame = stage.getBoundingClientRect();
  const from = content.getBoundingClientRect();
  const card = page.getBoundingClientRect();
  const top = slot.getBoundingClientRect().top;
  // A split workspace has two slots under the same row of toolbars.
  const to = new DOMRect(card.left, top, card.width, card.bottom - top);
  if (!from.width || !from.height || !to.width || !to.height) return;
  const inset = [to.top - frame.top, frame.right - to.right, frame.bottom - to.bottom, to.left - frame.left];
  const dx = to.left - from.left + (to.width - from.width) / 2;
  const dy = to.top - from.top + (to.height - from.height) / 2;
  const scale = Math.min(to.width / from.width, to.height / from.height);
  const radius = getComputedStyle(page).borderRadius;
  const sidebar = root.querySelector<HTMLElement>(".sidebar-track:not([inert]) .sidebar");
  const toolbars = root.querySelectorAll<HTMLElement>(".horizontal-bar, .browser-toolbar, .pane-header");

  // Read geometry before starting any transforms. Avoid animating offscreen tabs.
  function visible(selector: string) {
    return Array.from(root.querySelectorAll<HTMLElement>(selector)).flatMap(el => {
      const rect = el.getBoundingClientRect();
      return rect.width && rect.height && rect.bottom > 0 && rect.top < frame.bottom
        ? [{ el, small: rect.width <= 80 }] : [];
    });
  }
  const sidebarItems = sidebar ? visible(
    ".sidebar :is(.titlebar-identity, .split-sidebar-top) > button, " +
    ".sidebar :is(.space-name, .favorite-tile, .now-playing-stack, .update-notice), " +
    ".space-list:not([inert]) :is(.section-label, .pin-folder-header, .new-tab, .tab-row), " +
    ".workspace-switcher :is(.sidebar-action, .space-switch)",
  ) : visible(".reveal-sidebar");
  const toolbarItems = visible(".browser-navigation > button, .address-bar, .toolbar-actions > button, .pinned-extension");
  const homeItems = visible(".nt-home :is(.nt-brand, .nt-greeting h1, .nt-suggestions h2, .nt-suggestion, .nt-section-header, .nt-widget)");

  function play(el: HTMLElement, frames: Keyframe[], duration: number, delay = 0, easing = glide) {
    const animation = el.animate(frames, { duration, delay, easing, fill: "both" });
    animations.push(animation);
    return animation;
  }
  function pop(items: ReturnType<typeof visible>, start: number, interval: number, maxStagger = 240) {
    // Bound the stagger even for restored workspaces with many tabs.
    const step = Math.min(interval, maxStagger / Math.max(1, items.length - 1));
    items.forEach(({ el, small }, i) => {
      play(el, [
        { opacity: 0, scale: small ? ".48" : ".84", translate: "0 6px" },
        { opacity: 1, scale: "1", translate: "0 0" },
      ], 460, start + step * i, spring);
    });
  }

  play(stage, [
    { clipPath: "inset(0px 0px 0px 0px round 0px)" },
    { clipPath: `inset(${inset.map(n => n + "px").join(" ")} round ${radius})` },
  ], 490);
  play(content, [
    { transform: "none" },
    { transform: `translate(${dx}px, ${dy}px) scale(${scale})` },
  ], 490);
  play(content, [{ opacity: 1 }, { opacity: 0 }], 190, 165, "ease-in-out");
  const fade = play(stage, [{ opacity: 1 }, { opacity: 0 }], 240, 265, "ease-in-out");

  if (sidebar && slide) {
    const side = root.classList.contains("sidebar-right") ? "100%" : "-100%";
    play(sidebar, [{ translate: `${side} 0` }, { translate: "0 0" }], 510, 30);
  }
  for (const toolbar of toolbars) play(toolbar, [{ opacity: 0 }, { opacity: 1 }], 255, 145);
  const springStart = 235;
  pop(sidebarItems, springStart, 100, 1400);
  pop(toolbarItems, springStart + 70, 44);
  pop(homeItems, springStart + 250, 36);
  return fade;
}

export function useOnboardingExit(shell: Ref<HTMLElement | undefined>, reduced: Ref<boolean>, reportChrome: () => void) {
  const b = useBrowser();
  const leaving = ref(false);
  const enabled = computed(() => !reduced.value && b.animationOn("onboarding"));
  let finish: (() => void) | undefined;
  watch(enabled, value => { if (!value) finish?.(); });
  watch(() => b.onboardingOpen, async (open, _, cleanup) => {
    if (open) return;
    if (!enabled.value || !shell.value || document.hidden) {
      b.onboardingDismissed();
      return;
    }
    leaving.value = true;
    const events = new AbortController();
    const animations: Animation[] = [];
    function stop() {
      events.abort();
      animations.splice(0).forEach(animation => animation.cancel());
      leaving.value = false;
      finish = undefined;
    }
    function complete() {
      if (events.signal.aborted) return;
      stop();
      // Native hit testing must use the final, unscaled toolbar bounds.
      reportChrome();
      b.onboardingDismissed();
    }
    cleanup(stop);
    finish = complete;
    await nextTick();
    if (events.signal.aborted) return;
    try {
      for (const event of ["resize", "pointerdown", "keydown", "visibilitychange"]) {
        window.addEventListener(event, complete, { capture: true, signal: events.signal });
      }
      const fade = enterBrowser(shell.value!, b.animationOn("sidebarSlide"), animations);
      if (fade) await fade.finished;
      leaving.value = false;
      await Promise.allSettled(animations.map(animation => animation.finished));
    } catch (error) {
      if (!events.signal.aborted) console.warn("Onboarding transition interrupted", error);
    } finally {
      complete();
    }
  });
  return leaving;
}
