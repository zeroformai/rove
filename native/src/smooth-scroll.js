// Give fragment links and default viewport scrolls a smooth transition.
// Leave site-defined behavior, nested scrollers and explicit instant jumps alone.
(() => {
  if (window !== window.top || !('adoptedStyleSheets' in document)) return;
  let sheet;
  addEventListener('__rove_page_motion', event => {
    if (event.detail?.reduce === false && !sheet) {
      sheet = new CSSStyleSheet();
      sheet.replaceSync(`@layer {
        @media (prefers-reduced-motion: no-preference) {
          :where(:root) { scroll-behavior: smooth; }
        }
      }`);
      document.adoptedStyleSheets.push(sheet);
    }
    if (sheet) sheet.disabled = event.detail?.reduce !== false;
  });
})();
