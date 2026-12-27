import { useBrowser } from "../stores/browser";

export function useNavigationPress(reducedMotion: MediaQueryList) {
  const b = useBrowser();
  return function pressIcon(event: MouseEvent) {
    if (reducedMotion.matches || b.settings.reduceMotion || !b.animationOn("navigation")) return;
    const button = (event.target as Element).closest<HTMLButtonElement>("button.icon-button");
    const icon = button?.firstElementChild;
    if (!button || button.disabled || !icon || button.classList.contains("sidebar-focus-toggle")) return;
    for (const animation of [...button.getAnimations(), ...icon.getAnimations()]) animation.cancel();
    button.animate([{ backgroundColor: "var(--navigation-press)" }, {}], {
      duration: 260, easing: "ease-out",
    });
    const direction = icon.classList.contains("navigation-back") ? -1 : 1;
    const pressed = icon.classList.contains("navigation-arrow")
      ? `translateX(${direction * 2.5}px) scale(.8)`
      : "scale(.72)";
    icon.animate([
      { transform: "none", easing: "ease-out" },
      { transform: pressed, offset: .22, easing: "cubic-bezier(.2, .8, .25, 1)" },
      { transform: "none" },
    ], { duration: 240 });
  };
}
