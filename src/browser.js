(() => {
  // Theme links and window.open stay inside the current preview.
  const navigate = (url) => {
    try {
      const target = new URL(url, location.href);
      if (target.origin === location.origin) location.assign(target.href);
    } catch (_) {}
  };

  window.open = (url) => {
    if (url) navigate(url);
    return null;
  };

  const follow = (event) => {
    const link = event.target.closest?.("a[href]");
    if (!link || link.hasAttribute("download")) return;
    const target = link.target || document.querySelector("base[target]")?.target;
    if ((target && target !== "_self") || event.ctrlKey || event.metaKey ||
        event.shiftKey || event.type === "auxclick") {
      event.preventDefault();
      navigate(link.href);
    }
  };
  document.addEventListener("click", follow, true);
  document.addEventListener("auxclick", (event) => {
    if (event.button === 1) follow(event);
  }, true);
})();
