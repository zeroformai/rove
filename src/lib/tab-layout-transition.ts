import { onBeforeUnmount, watch } from "vue";
import type { useBrowser } from "../stores/browser";

// Capture the old strip before Vue unmounts it. The live toolbar, native hit
// regions and WebView bounds can then go straight to their final positions.
export function useTabLayoutTransition(b: ReturnType<typeof useBrowser>, update: () => void) {
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const disabled = () => b.settings.reduceMotion || !b.animationOn("tabLayout");
  let current: ViewTransition | undefined;
  let acknowledge: (() => void) | undefined;
  watch(() => b.settings.horizontalTabs, () => acknowledge?.(), { flush: "post" });
  const stop = () => current?.skipTransition();
  watch(disabled, value => { if (value) stop(); });
  onBeforeUnmount(stop);

  return () => {
    stop();
    if (!document.startViewTransition || document.hidden || reduced.matches || disabled()) return update();

    const root = document.documentElement;
    root.classList.add("tab-layout-motion");
    reduced.addEventListener("change", stop);
    const transition = document.startViewTransition(() => new Promise<void>(resolve => {
      // The native host acknowledges settings asynchronously. Never hold the
      // old frame indefinitely if a settings update fails.
      const timeout = setTimeout(() => {
        transition.skipTransition();
        resolve();
      }, 250);
      acknowledge = () => {
        clearTimeout(timeout);
        resolve();
      };
      update();
    }));
    current = transition;
    void transition.ready.catch(() => { /* Interrupted before capture. */ });
    const cleanup = () => {
      if (current !== transition) return;
      current = undefined;
      acknowledge = undefined;
      reduced.removeEventListener("change", stop);
      root.classList.remove("tab-layout-motion");
    };
    void transition.finished.then(cleanup, cleanup);
  };
}
