function (input) {
  const { config, theme, data, templates } = input;
  const views = new Map();
  const routes = new Map();
  const helpers = new Map();
  const generators = new Map();
  const skipped = [];
  const escape = value => String(value ?? '').replace(/[&<>"']/g, character => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&#34;', "'": '&#39;' })[character]);
  const strip = value => String(value ?? '').replace(/<[^>]*>/g, '');
  const asArray = value => value == null ? [] : Array.isArray(value) ? value : [value];
  const date = (value, pattern = config.date_format || 'YYYY-MM-DD') => __date(value instanceof Date ? value.toISOString() : String(value || ''), pattern);
  const makeDate = value => {
    const result = new Date(value);
    result.format = pattern => date(result, pattern);
    return result;
  };
  const collection = items => ({
    length: items.length,
    toArray: () => items.slice(),
    forEach: callback => items.forEach(callback),
    each: callback => items.forEach(callback),
    map: callback => items.map(callback),
    filter: callback => collection(items.filter(callback)),
    find: callback => items.find(callback),
    findOne: query => items.find(item => Object.entries(query).every(([key, value]) => item[key] === value)),
    first: () => items[0],
    last: () => items[items.length - 1],
    limit: count => collection(items.slice(0, count)),
    skip: count => collection(items.slice(count)),
    sort: (field, order = 1) => collection(items.slice().sort(typeof field === 'function' ? field : (left, right) => (left[field] > right[field] ? 1 : left[field] < right[field] ? -1 : 0) * order))
  });
  function routeKey(value) {
    value = String(value || '').split(/[?#]/)[0].replace(/^\/+/, '');
    return !value || value.endsWith('/') ? value + 'index.html' : value;
  }
  function urlFor(value) {
    value = String(value ?? '');
    if (/^(?:[a-z][a-z\d+.-]*:|\/\/|#)/i.test(value)) return value;
    if (config.pretty_urls?.trailing_index === false) value = value.replace(/(^|\/)index\.html$/, '$1');
    const root = config.root;
    return root !== '/' && value.startsWith(root) ? value : root + value.replace(/^\/+/, '');
  }
  function sourceRoute(document) {
    if (document.permalink) return routeKey(String(document.permalink).replace(/^[a-z]+:\/\/[^/]+/i, ''));
    if (!document._post) return document.source.replace(/\.[^.]+$/, '.html');
    const title = document.slug || document.source.replace(/^_(posts|drafts)\//, '').replace(/\.[^.]+$/, '');
    const tokens = { ...document, year: date(document.date, 'YYYY'), month: date(document.date, 'MM'), day: date(document.date, 'DD'), i_month: date(document.date, 'M'), i_day: date(document.date, 'D'), title, name: title.split('/').pop(), category: asArray(document.categories)[0] || 'uncategorized' };
    return routeKey(String(config.permalink || ':year/:month/:day/:title/').replace(/:([a-z_]+)/g, (_, key) => String(tokens[key] ?? '')));
  }
  const documents = input.documents.map(document => ({ ...document, path: sourceRoute(document), date: makeDate(document.date), updated: makeDate(document.updated) }));
  const posts = documents.filter(document => document._post).sort((left, right) => right.date - left.date);
  const pages = documents.filter(document => !document._post);
  const taxonomies = { categories: new Map(), tags: new Map() };
  for (let index = 0; index < posts.length; index++) {
    const document = posts[index];
    document.prev = posts[index - 1];
    document.next = posts[index + 1];
    for (const type of ['categories', 'tags']) {
      const values = asArray(document[type] ?? document[type === 'categories' ? 'category' : 'tag']);
      const paths = type === 'categories'
        ? (values.some(Array.isArray) ? values.map(asArray) : [values]).flatMap(group => group.map((_, offset) => group.slice(0, offset + 1)))
        : values.map(value => [value]);
      const items = new Set();
      for (const path of paths) {
        const names = path.filter(value => value != null && String(value).trim()).map(value => String(value).trim());
        if (!names.length) continue;
        const slug = names.join('/');
        if (!taxonomies[type].has(slug)) taxonomies[type].set(slug, { name: names[names.length - 1], slug, path: (config[type === 'categories' ? 'category_dir' : 'tag_dir'] || type) + '/' + slug + '/', _posts: [] });
        const item = taxonomies[type].get(slug);
        if (!items.has(item)) { item._posts.push(document); items.add(item); }
      }
      document[type] = collection([...items]);
    }
  }
  for (const map of Object.values(taxonomies)) {
    for (const item of map.values()) { item.posts = collection(item._posts); delete item._posts; }
  }
  const site = { posts: collection(posts), pages: collection(pages), categories: collection([...taxonomies.categories.values()]), tags: collection([...taxonomies.tags.values()]), data };
  for (const document of documents) {
    document.permalink = config.url.replace(/\/$/, '') + '/' + document.path;
    document.excerpt = document.excerpt || document.content.split(/<!--\s*more\s*-->/i)[0];
    document.categories ||= collection([]);
    document.tags ||= collection([]);
    document.posts = site.posts;
    routes.set(routeKey(document.path), { document, layout: document.layout });
  }
  const hexo = {
    config, theme: { config: theme },
    locals: { get: name => site[name] },
    render: { renderSync: options => __markdown(String(options.text || '')) },
    extend: {
      helper: { register: (name, callback) => helpers.set(name, callback) },
      generator: { register: (name, callback) => generators.set(name, callback) },
      filter: { register: () => {} },
      tag: { register: () => {} }
    }
  };
  class UnsupportedModule extends Error {}
  function require(name) { throw new UnsupportedModule('免安装预览无法运行 Node.js 模块 · ' + name); }
  for (const [name, script] of Object.entries(input.scripts)) {
    try { new Function('hexo', 'require', 'module', 'exports', script)(hexo, require, { exports: {} }, {}); }
    catch (error) {
      if (error instanceof UnsupportedModule) skipped.push(name);
      else throw new Error('主题脚本 ' + name + ' · ' + error.message);
    }
  }
  function addRoute(path, layout, document = {}) {
    const key = routeKey(path);
    if (!routes.has(key)) routes.set(key, { layout, document: { title: '', content: '', date: makeDate(new Date().toISOString()), categories: collection([]), tags: collection([]), current: 1, total: 1, posts: site.posts, ...document, path: key, layout } });
  }
  if (templates['index.ejs']) addRoute('index.html', 'index');
  if (templates['archive.ejs']) addRoute((config.archive_dir || 'archives') + '/', 'archive');
  for (const type of ['categories', 'tags']) {
    const layout = type === 'categories' ? 'category' : 'tag';
    if (!templates[layout + '.ejs']) continue;
    for (const item of taxonomies[type].values()) addRoute(item.path, layout, { title: item.name, [layout]: item.name, posts: item.posts });
  }
  for (const [name, generate] of generators) {
    const output = generate.call(hexo, site);
    if (output && typeof output.then === 'function') continue;
    for (const entry of asArray(output)) {
      if (!entry?.path) continue;
      if (typeof entry.data === 'string' && !entry.layout) routes.set(routeKey(entry.path), { raw: entry.data });
      else addRoute(entry.path, entry.layout || 'page', entry.data);
    }
  }
  for (const entry of doubanRoutes(config, input.douban, path => routes.has(path))) {
    if (entry.layout) {
      const layout = entry.layout.find(name => templates[viewName(name)]) || entry.layout[0];
      addRoute(entry.path, layout, entry.data);
    } else if (!routes.has(entry.path)) {
      routes.set(entry.path, { raw: entry.data, type: 'text/javascript; charset=utf-8' });
    }
  }
  function viewName(name, from = '') {
    const components = (String(name).startsWith('.') ? from.split('/').slice(0, -1).join('/') + '/' + name : name).split('/');
    const path = [];
    for (const component of components) {
      if (!component || component === '.') continue;
      if (component === '..') { if (!path.length) throw new Error('模板路径超出主题目录'); path.pop(); }
      else path.push(component);
    }
    return path.join('/').replace(/\.ejs$/, '') + '.ejs';
  }
  function compile(name) {
    if (views.has(name)) return views.get(name);
    const template = templates[name];
    if (template == null) throw new Error('找不到主题模板 · ' + name);
    const matcher = /<%([=_#%\-]?)([\s\S]*?)([-_]?%>)/g;
    let code = 'let __output = "";\n';
    let offset = 0;
    let trim = '';
    const append = text => { code += '__output += ' + JSON.stringify(text) + ';\n'; };
    for (const match of template.matchAll(matcher)) {
      let text = template.slice(offset, match.index);
      if (trim === '-') text = text.replace(/^\r?\n/, '');
      if (trim === '_') text = text.replace(/^\s+/, '');
      if (match[1] === '_') text = text.replace(/\s+$/, '');
      append(text);
      const script = match[2];
      if (match[1] === '=') code += '__output += __escape(' + script + ');\n';
      else if (match[1] === '-') code += '__output += (' + script + ') ?? "";\n';
      else if (match[1] === '%') append('<%' + script + '%>');
      else if (match[1] !== '#') code += script + '\n';
      offset = match.index + match[0].length;
      trim = match[3][0];
    }
    let tail = template.slice(offset);
    if (trim === '-') tail = tail.replace(/^\r?\n/, '');
    if (trim === '_') tail = tail.replace(/^\s+/, '');
    append(tail);
    const render = new Function('__locals', '__escape', 'with (__locals) {\n' + code + 'return __output;\n}');
    views.set(name, render);
    return render;
  }
  let depth = 0;
  function renderView(name, locals, from) {
    name = viewName(name, from);
    if (++depth > 64) throw new Error('主题模板嵌套层数过多');
    try {
      const scope = { ...locals };
      for (const [key, helper] of helpers) scope[key] = (...args) => helper.apply(scope, args);
      scope.partial = scope.include = (file, extra = {}) => renderView(file, { ...scope, ...extra }, name);
      return compile(name).call(scope, scope, escape);
    } catch (error) { throw new Error(name + ' · ' + error.message); }
    finally { depth--; }
  }
  function render(route) {
    const entry = routes.get(routeKey(route)) || routes.get(routeKey(route.replace(/\/?$/, '/'))) || routes.get(route + '.html');
    if (!entry) return null;
    if (entry.raw != null) return [entry.raw, entry.type || (route.endsWith('.json') ? 'application/json; charset=utf-8' : 'text/plain; charset=utf-8')];
    const page = entry.document;
    const locals = {
      site, page, config, theme, cache: false,
      url: page.permalink, path: page.path,
      date, time: (value, pattern = config.time_format || 'HH:mm:ss') => date(value, pattern),
      date_xml: value => new Date(value).toISOString(),
      url_for: urlFor,
      full_url_for: value => /^(?:[a-z][a-z\d+.-]*:|\/\/)/i.test(value) ? value : config.url.replace(/^(https?:\/\/[^/]+).*$/, '$1') + urlFor(value),
      strip_html: strip, escape_html: escape, markdown: __markdown,
      is_post: () => page._post === true, is_page: () => !page._post,
      is_home: () => routeKey(route) === 'index.html',
      is_archive: () => entry.layout === 'archive', is_category: () => entry.layout === 'category', is_tag: () => entry.layout === 'tag',
      css: files => asArray(files).map(file => '<link rel="stylesheet" href="' + escape(urlFor(file.endsWith('.css') ? file : file + '.css')) + '">').join('\n'),
      js: files => asArray(files).map(file => '<script src="' + escape(urlFor(file.endsWith('.js') ? file : file + '.js')) + '"></script>').join('\n')
    };
    if (entry.layout === false || entry.layout === 'false') return [page.content, 'text/html; charset=utf-8'];
    const layout = asArray(entry.layout).find(name => templates[viewName(name)]) || asArray(entry.layout)[0];
    let html = renderView(layout || 'page', locals);
    if (templates['layout.ejs'] && layout !== 'layout') html = renderView('layout', { ...locals, body: html });
    return [html, 'text/html; charset=utf-8'];
  }
  const current = documents.find(document => document.source === input.selected);
  const selected = input.previewRoute || current?.path;
  if (!selected) throw new Error('未读取当前文章 · ' + input.selected);
  return {
    render,
    manifest: () => ({ selected: selected.replace(/(^|\/)index\.html$/, '$1'), assets: documents.filter(document => document._post).map(document => ({ source: document.source, path: document.path.replace(/[^/]*$/, '') })), skipped })
  };
}
