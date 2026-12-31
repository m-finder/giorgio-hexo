(() => {
  const send = message => window.ipc?.postMessage(message);
  document.addEventListener('keydown', event => {
    if (event.isComposing || event.altKey) return;
    const primary = /Mac|iPhone|iPad/.test(navigator.platform) ? event.metaKey : event.ctrlKey;
    const key = event.key.toLowerCase();
    let message;
    if (key === 'escape' && !event.ctrlKey && !event.metaKey && !event.shiftKey) message = 'back';
    else if (primary && key === 'enter' && !event.shiftKey) message = 'back';
    else if (key === 'f5' || primary && key === 'r' && !event.shiftKey) message = 'refresh';
    else if (primary && (key === 'q' || key === 'w') && !event.shiftKey) message = 'quit';
    else if (primary && key === 's') { event.preventDefault(); return; }
    if (message) {
      event.preventDefault();
      send(message);
    }
  }, true);
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => send('ready'), { once: true });
  } else {
    send('ready');
  }

  const isExternal = target => target.origin !== location.origin &&
    (target.protocol === 'http:' || target.protocol === 'https:');

  const navigate = (url) => {
    try {
      const target = new URL(url, location.href);
      if (isExternal(target)) {
        send(target.href);
      } else if (target.origin === location.origin) {
        location.assign(target.href);
      }
    } catch (_) {}
  };

  window.open = (url) => {
    if (url) navigate(url);
    return null;
  };

  const follow = (event) => {
    const link = event.target.closest?.("a[href]");
    if (!link) return;
    try {
      const url = new URL(link.href, location.href);
      if (isExternal(url)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        send(url.href);
        return;
      }
    } catch (_) { return; }
    if (link.hasAttribute("download")) return;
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
