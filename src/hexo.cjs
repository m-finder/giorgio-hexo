const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const { createRequire } = require('node:module')
const { base, config, theme, themePath, source, article, previewRoute, deploy } = JSON.parse(process.argv[1])
const project = process.cwd()
const local = createRequire(path.join(project, 'package.json'))
const Hexo = local('hexo')

function mount(name, target = path.resolve(project, name)) {
  const link = path.resolve(base, name)
  if (!link.startsWith(base + path.sep)) throw Error('无效的项目路径')
  if (!fs.existsSync(target)) return
  fs.mkdirSync(path.dirname(link), { recursive: true })
  fs.symlinkSync(target, link, 'junction')
}

function themeFallback(config, overrides) {
  const fallback = { ...config }
  for (const [key, value] of Object.entries(overrides)) {
    if (!Object.hasOwn(fallback, key)) continue
    if (value?.constructor === Object && fallback[key]?.constructor === Object) {
      fallback[key] = themeFallback(fallback[key], value)
    } else {
      delete fallback[key]
    }
  }
  return fallback
}

function prioritizeThemeConfig(hexo) {
  const files = ['yml', 'yaml', 'json'].map(ext => path.join(base, `_config.${theme}.${ext}`))
  const defaults = path.join(base, 'themes', theme, '_config.yml')
  let overrides
  hexo.extend.filter.register('after_render:json', (data, file) => {
    if (!overrides && files.includes(file?.path) && data && typeof data === 'object') {
      overrides = data
      hexo.config.theme_config = themeFallback(hexo.config.theme_config, overrides)
    }
    if (overrides && file?.path === defaults) return themeFallback(data, overrides)
    return data
  })
}

async function run() {
  const pkg = local('./package.json')
  pkg.hexo ||= {}
  pkg.dependencies ||= {}
  for (const ext of ['ejs', 'pug']) {
    const plugin = 'hexo-renderer-' + ext
    if (fs.existsSync(path.join(themePath, 'layout', 'post.' + ext)) && !pkg.dependencies[plugin]) {
      try { local.resolve(plugin) } catch { throw Error('缺少主题渲染器 ' + plugin) }
      pkg.dependencies[plugin] = '*'
    }
  }
  fs.writeFileSync(path.join(base, 'package.json'), JSON.stringify(pkg))
  for (const name of fs.readdirSync(project)) {
    if (/^_config[.].*[a-z]$/i.test(name) && fs.statSync(name).isFile()) {
      fs.copyFileSync(name, path.join(base, name))
    }
  }
  for (const dir of [source, 'scripts', 'node_modules', 'scaffolds']) mount(dir)
  mount(path.join('themes', theme), themePath)
  const hexo = new Hexo(base, { config, _: [deploy ? 'deploy' : 'generate'] })
  if (!deploy) prioritizeThemeConfig(hexo)
  const errors = []
  const logError = hexo.log.error.bind(hexo.log)
  hexo.log.error = (...args) => {
    errors.push(args.map(x => x?.err?.message || String(x)).join(' '))
    logError(...args)
  }
  await hexo.init()
  if (errors.length) throw Error(errors.join('\n'))
  if (deploy) {
    const targets = [hexo.config.deploy].flat().filter(item => item?.type)
    if (!targets.length) throw Error('请在站点配置中设置 deploy.type')
    for (const {type} of targets) {
      if (!hexo.extend.deployer.get(type)) throw Error('缺少发布插件 hexo-deployer-' + type)
    }
    hexo.public_dir = path.join(base, 'public') + path.sep
    await hexo.call('generate', {_: [], bail: true})
    if (errors.length) throw Error(errors.join('\n'))
    await hexo.call('deploy', {_: []})
    if (errors.length) throw Error(errors.join('\n'))
    await hexo.exit()
    return
  }

  const server = http.createServer()
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve))
  const origin = 'http://127.0.0.1:' + server.address().port
  const root = hexo.config.root
  hexo.config.url = origin + root.replace(/\/$/, '')
  hexo.config.future = true
  const showDrafts = hexo.config.render_drafts
  hexo.config.render_drafts = true
  hexo.extend.filter.register('before_generate', async () => {
    const posts = hexo.model('Post')
    for (const post of posts.find({ published: false }).toArray()) {
      if (post.source === article) await posts.updateById(post._id, { published: true })
      else if (!showDrafts) await posts.removeById(post._id)
    }
    hexo.locals.invalidate()
  }, 0)
  const douban = path.join(base, 'douban.json')
  if (fs.existsSync(douban)) {
    const cache = JSON.parse(fs.readFileSync(douban, 'utf8'))
    hexo.extend.generator.register('giorgio-preview-douban', locals => {
      const existing = new Set(locals.pages.toArray().map(page => hexo.route.format(page.path)))
      return doubanRoutes(hexo.config, cache, (path, slug) =>
        existing.has(path) || (hexo.config.douban.builtin && hexo.extend.generator.get(slug)))
    })
  }
  await hexo.load()
  const doc = ['Post', 'Page'].map(type => hexo.model(type).findOne({source: article})).find(Boolean)
  const selected = previewRoute || doc?.path
  if (!selected) throw Error('Hexo 未读取当前文章 · ' + article)
  const route = hexo.route.format(selected)
  const stream = hexo.route.get(route)
  if (!stream) throw Error('主题未生成当前文章的页面 · ' + route)
  const parts = []
  for await (const chunk of stream) parts.push(Buffer.from(chunk))
  const page = Buffer.concat(parts)
  if (!page.length || errors.length) throw Error(errors.join('\n') || '当前文章渲染为空')
  let mime
  try { mime = local('mime-types') } catch {}
  const types = {html:'text/html', css:'text/css', js:'text/javascript', svg:'image/svg+xml', jpg:'image/jpeg', png:'image/png', webp:'image/webp', json:'application/json', woff2:'font/woff2'}
  const routes = new Set(hexo.route.list())
  server.on('request', (req, res) => {
    try {
      if (req.headers.host !== origin.slice(7) || !['GET','HEAD'].includes(req.method)) {
        return res.writeHead(403).end()
      }
      const url = decodeURIComponent(new URL(req.url, origin).pathname)
      const key = hexo.route.format(url.startsWith(root) ? url.slice(root.length) : url)
      const match = [key, key + '/index.html', key + '.html'].find(item => routes.has(item))
      if (!match) return res.writeHead(404, {'Content-Type': 'text/plain; charset=utf-8'}).end('404 Not Found')
      const type = mime?.contentType(path.extname(match)) || types[match.split('.').pop()] || 'application/octet-stream'
      res.setHeader('Content-Type', type)
      res.setHeader('Cache-Control', 'no-store')
      if (req.method === 'HEAD') return res.end()
      if (match === route) return res.end(page)
      hexo.route.get(match).on('error', () => res.destroy()).pipe(res)
    } catch { res.writeHead(400).end() }
  })
  const url = origin + root + route.replace(/(^|\/)index\.html$/, '$1').split('/').map(encodeURIComponent).join('/')
  fs.writeFileSync(path.join(base, 'ready.tmp'), url)
  fs.renameSync(path.join(base, 'ready.tmp'), path.join(base, 'ready'))
  process.stdin.on('end', () => process.exit(0)).resume()
}
run().catch(err => { console.error(err.message || err); process.exit(1) })
