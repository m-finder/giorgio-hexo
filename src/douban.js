function mountDouban({ options, source, css }) {
  const list = document.querySelector(options.selector);
  if (!list) return;
  const cdn = 'https://cdn.jsdelivr.net/npm/idouban@1.1.3/dist/';
  const load = () => {
    if (!list.isConnected) return;
    const style = document.createElement('link');
    style.rel = 'stylesheet';
    style.href = css || cdn + 'index.css';
    const script = document.createElement('script');
    script.src = source || cdn + 'index.js';
    if (!source) {
      script.crossOrigin = 'anonymous';
      script.integrity = 'sha384-S3R1yqxDZSb4pnd7ypimpJwNKdjGz4Djh7ZD/Vkx00pZinOnoTT/+RwMUKf9qHMZ';
    }
    function failed() {
      clearTimeout(timer);
      if (!list.firstChild) list.textContent = '豆瓣加载失败';
    }
    const timer = setTimeout(failed, 12000);
    script.onerror = failed;
    script.onload = async () => {
      try {
        if (list.isConnected) await window.idouban.init(options);
      } catch {
        failed();
      } finally {
        clearTimeout(timer);
      }
    };
    list.after(style, script);
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', load, { once: true });
  else load();
}

function doubanRoutes(config, cache, exists) {
  const routes = [];
  const scripts = new Map();
  const { douban, root } = config;
  const titles = { book: '读书', movie: '电影', game: '游戏', song: '音乐' };
  for (const [type, title] of Object.entries(titles)) {
    const entry = cache[type];
    const slug = type + 's';
    const page = douban?.[type];
    if (!page || !entry || exists(entry.path, slug)) continue;
    const options = {
      selector: '#idouban', type, douban_id: douban.id, lang: config.lang,
      quote: page.quote, page_size: douban.item_per_page || 10,
      max_line: douban.meta_max_line || 4, actions: page.actions
    };
    const match = entry.init?.trim().match(/^idouban\.init\(([\s\S]+)\);?$/);
    if (match && !douban.dynamic) {
      try {
        const saved = JSON.parse(match[1]);
        if (saved.type === type && String(saved.douban_id) === String(douban.id) && Array.isArray(saved.data_list)) {
          options.data_list = saved.data_list;
        }
      } catch (_) {}
    }
    const local = cache[entry.script];
    if (local) scripts.set(entry.script, local);
    const source = local ? root + entry.script : null;
    const css = entry.css && /^[a-z0-9+/=]+$/i.test(entry.css) ? 'data:text/css;base64,' + entry.css : null;
    const boot = 'js/douban/preview-' + type + '.js';
    scripts.set(boot, `(${mountDouban})(${JSON.stringify({ options, source, css })});`);
    const content = `<div id="idouban"></div><script src="${root}${boot}"></script>`;
    routes.push({
      path: entry.path,
      layout: [douban.customize_layout || 'page', 'post'],
      data: { ...page, title: page.title || title, slug, ...page.option, path: entry.path, content }
    });
  }
  for (const [path, data] of scripts) routes.push({ path, data });
  return routes;
}
