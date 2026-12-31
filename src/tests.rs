use crate::{
    blog::{Blog, Document, PostCategory, Section, front_matter},
    runtime::{self, PushPlan},
    word_count,
};
use std::{fs, path::Path, process::Command};
use tempfile::{TempDir, tempdir};

fn fixture() -> TempDir {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for name in [
        "content/_posts",
        "content/about",
        "content/_data",
        "scaffolds",
        "themes/ink/layout",
    ] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    for (name, value) in [
        (
            "_config.yml",
            "title: 岸边\ntheme: ink\nsource_dir: content\nnew_post_name: :year/:title.md\n",
        ),
        ("_config.ink.yml", "color: blue"),
        (
            "content/_posts/one.md",
            "---\ntitle: 测试文章\ndate: 2026-12-10 11:30:00\n---\n正文",
        ),
        ("content/about/index.md", "---\ntitle: 关于\n---\n"),
        ("content/_data/site.json", "{}"),
        (
            "scaffolds/post.md",
            "---\ntitle: '{{ title }}'\ndate: {{ date }}\ncategories: 随笔\n---\n正文",
        ),
        ("themes/ink/layout/post.ejs", "<%- page.content %>"),
        ("db.json", "{}"),
    ] {
        fs::write(root.join(name), value).unwrap();
    }
    dir
}

fn preview_request(session: &runtime::Preview, path: &str) -> String {
    use std::io::{Read, Write};
    let (host, current) = session
        .url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let path = if path.is_empty() { current } else { path };
    let mut socket = std::net::TcpStream::connect(host).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        socket,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn preview_renders_ejs_without_blog_dependencies() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("themes/ink/_config.yml"),
        "color: red\nmenu: 首页",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/title.ejs"),
        "<%= label %> · <%= theme.color %> · <%= theme.menu %>",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/post.ejs"),
        concat!(
            "<%- partial('title', {label: page.title}) %>",
            "<%= date(page.date, 'YYYY 年 MM 月 DD 日') %>",
            "<%= page.categories.toArray()[0].name %>/<%= page.tags.toArray()[0].name %>",
            "<%- page.content %>",
        ),
    )
    .unwrap();
    let path = root.join("content/_drafts/随笔.md");
    fs::create_dir(path.parent().unwrap()).unwrap();
    let post = "\u{feff}---\r\ntitle: 云 & 海\r\ndate: 2026-01-03 14:15:16\r\ncategories: 生活\r\ntags: [随笔]\r\npublished: false\r\n---\r\n## 正文\r\n\r\n**内容**";
    fs::write(&path, post).unwrap();
    let blog = Blog::open(root).unwrap();
    let preview = runtime::Preview::start(&blog, &path.canonicalize().unwrap()).unwrap();
    let html = preview_request(&preview, "");
    assert!(html.contains("云 &amp; 海 · blue · 首页"), "{html}");
    assert!(html.contains("2026 年 01 月 03 日生活/随笔"));
    assert!(html.contains("<h2>正文</h2>"));
    assert!(html.contains("<strong>内容</strong>"));
    assert!(!html.contains("published:"));
    assert_eq!(fs::read_to_string(path).unwrap(), post);
    for name in ["package.json", "node_modules", "public"] {
        assert!(!root.join(name).exists());
    }
}

#[test]
fn preview_serves_themed_pages_and_only_public_assets() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("themes/ink/source/css")).unwrap();
    fs::write(root.join("themes/ink/source/css/main.css"), "p{color:red}").unwrap();
    fs::write(root.join("content/about/示例.png"), "image").unwrap();
    fs::write(
        root.join("themes/ink/layout/page.ejs"),
        "<h1><%= page.title %></h1><%- page.content %>",
    )
    .unwrap();
    fs::write(
        root.join("content/about/index.md"),
        "title: 关于\n---\n![图](示例.png)",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let preview = runtime::Preview::start(&blog, &blog.source.join("about/index.md")).unwrap();
    assert!(preview_request(&preview, "").contains("<h1>关于</h1><p><img"));
    assert!(preview_request(&preview, "css/main.css?v=1").ends_with("p{color:red}"));
    assert!(preview_request(&preview, "about/%E7%A4%BA%E4%BE%8B.png").ends_with("image"));
    for path in [
        "%2e%2e/_config.yml",
        "_data/site.json",
        "_posts/one.md",
        "_config.yml",
    ] {
        assert!(
            preview_request(&preview, path).starts_with("HTTP/1.1 404"),
            "{path}"
        );
    }
}

#[test]
fn preview_renders_published_douban_lists_with_the_current_theme() {
    let (dir, _remote) = git_fixture();
    let root = dir.path();
    fs::write(
        root.join("_config.yml"),
        concat!(
            "theme: ink\nsource_dir: content\nroot: /blog/\npublic_dir: dist\n",
            "douban:\n  id: 42\n  item_per_page: 7\n  meta_max_line: 3\n",
            "  book: {title: 本地书单, quote: 读书笔记}\n  movie: {}\n  game: {path: play/index.html}\n",
        ),
    )
    .unwrap();
    let template = root.join("themes/ink/layout/page.ejs");
    fs::write(&template, "<h1><%= page.title %></h1><%- page.content %>").unwrap();
    fs::write(
        root.join("themes/ink/layout/layout.ejs"),
        "<main class=\"<%= theme.color %>\"><%- body %></main>",
    )
    .unwrap();
    fs::create_dir_all(root.join("js/douban")).unwrap();
    fs::write(root.join("js/douban/list.js"), "window.idouban = {}").unwrap();
    for (path, kind) in [("books", "book"), ("movies", "movie"), ("play", "game")] {
        fs::create_dir(root.join(path)).unwrap();
        fs::write(
            root.join(path).join("index.html"),
            format!(r#"<h1>旧模板</h1><script src="/blog/js/douban/list.js"></script><script src="/blog/js/douban/{kind}.js"></script>"#),
        )
        .unwrap();
        fs::write(
            root.join(format!("js/douban/{kind}.js")),
            format!(
                r#"idouban.init({{"type":"{kind}","douban_id":42,"data_list":["{kind}条目"]}});"#
            ),
        )
        .unwrap();
    }
    git(root, &["add", "books", "movies", "play", "js"]);
    git(root, &["commit", "-m", "Generate Douban pages"]);
    git(
        root,
        &["update-ref", "refs/remotes/origin/gh-pages", "HEAD"],
    );
    let blog = Blog::open(root).unwrap();
    let post = blog.source.join("_posts/one.md");
    let preview = runtime::Preview::start(&blog, &post).unwrap();
    for (path, kind, title) in [
        ("blog/books/?p=1", "book", "本地书单"),
        ("blog/movies/index.html", "movie", "电影"),
        ("blog/play", "game", "游戏"),
    ] {
        let response = preview_request(&preview, path);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.contains("Content-Type: text/html"));
        assert!(response.contains(&format!(r#"<main class="blue"><h1>{title}</h1>"#)));
        assert!(!response.contains("旧模板"));
        let script = format!("blog/js/douban/preview-{kind}.js");
        assert!(response.contains(&format!(r#"src="/{script}""#)));
        let init = preview_request(&preview, &script);
        assert!(init.contains("javascript") && init.contains(&format!("{kind}条目")));
        assert!(init.contains(r#""page_size":7"#) && init.contains(r#""max_line":3"#));
        if kind == "book" {
            assert!(init.contains("读书笔记"));
        }
    }
    let script = preview_request(&preview, "blog/js/douban/list.js");
    assert!(script.contains("javascript") && script.ends_with("window.idouban = {}"));
    for path in [
        "blog/other/",
        "blog/games/",
        "books/",
        "blog/js/douban/book.js",
    ] {
        assert!(preview_request(&preview, path).starts_with("HTTP/1.1 404"));
    }
    drop(preview);
    fs::write(template, "<article><%- page.content %></article>").unwrap();
    fs::create_dir_all(root.join("dist/js/douban")).unwrap();
    fs::write(
        root.join("dist/js/douban/book.js"),
        r#"idouban.init({"type":"book","douban_id":99,"data_list":["其他账号"]})"#,
    )
    .unwrap();
    let preview = runtime::Preview::start(&blog, &post).unwrap();
    assert!(preview_request(&preview, "blog/books/").contains(r#"<article><div id="idouban">"#));
    let script = preview_request(&preview, "blog/js/douban/preview-book.js");
    assert!(script.contains(r#""douban_id":42"#) && !script.contains("data_list"));
}

#[test]
fn preview_keeps_uncached_douban_pages_inside_the_app() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("_config.yml"),
        concat!(
            "theme: ink\nsource_dir: content\nurl: https://example.org/blog/\n",
            "douban:\n  id: 42\n  customize_layout: shelf\n  book: {}\n  movie: {path: screen/index.html}\n  game: false\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/shelf.ejs"),
        "<section><%= page.slug %><%- page.content %></section>",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let preview = runtime::Preview::start(&blog, &blog.source.join("_posts/one.md")).unwrap();
    for (page, slug) in [("books", "books"), ("screen", "movies")] {
        let response = preview_request(&preview, &format!("blog/{page}/"));
        assert!(response.contains("Content-Type: text/html"));
        assert!(response.contains(&format!(r#"<section>{slug}<div id="idouban">"#)));
        assert!(!response.contains("<iframe"));
    }
    let missing = preview_request(&preview, "blog/games/");
    assert!(missing.starts_with("HTTP/1.1 404"));
    assert!(missing.contains("Content-Type: text/plain"));
}

#[test]
fn preview_includes_layout_only_source_pages() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir(root.join("content/categories")).unwrap();
    fs::write(
        root.join("content/categories/index.md"),
        "---\ntitle: 分类\nlayout: categories\n---\n",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/categories.ejs"),
        "<h1><%= page.title %></h1>",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let preview = runtime::Preview::start(&blog, &blog.source.join("_posts/one.md")).unwrap();
    let response = preview_request(&preview, "categories/");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("<h1>分类</h1>"));
}

#[test]
fn preview_uses_site_root_permalink_and_theme_helpers() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("_config.yml"), "title: 岸边\ntheme: ink\nsource_dir: content\nurl: https://example.org/blog/\ntimezone: Asia/Shanghai\npermalink: :year/:title/\ntheme_config:\n  color: green\n").unwrap();
    fs::create_dir(root.join("themes/ink/scripts")).unwrap();
    fs::write(root.join("themes/ink/scripts/data.js"), concat!(
        "hexo.extend.helper.register('stamp', function() {return this.theme.color + ':' + this.site.data.site.greeting});",
        "hexo.extend.generator.register('list', function(locals) { return {path:'links/index.html',layout:'post',data:{title:'列表',content:'<b>友链</b>'}}; });",
    )).unwrap();
    fs::write(
        root.join("content/_data/site.json"),
        r#"{"greeting":"你好"}"#,
    )
    .unwrap();
    fs::write(root.join("themes/ink/layout/post.ejs"), "<%- stamp() %><a href='<%= url_for(page.path) %>'><%= page.title %></a><time><%= date(page.date, 'YYYY-MM-DD HH:mm') %></time><%- page.content %>").unwrap();
    fs::write(
        root.join("content/_posts/one.md"),
        "---\ntitle: 文章标题\ndate: 2026-01-01T18:30:00Z\n---\n正文",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let preview = runtime::Preview::start(&blog, &blog.source.join("_posts/one.md")).unwrap();
    assert!(preview.url.ends_with("/blog/2026/one/"), "{}", preview.url);
    let html = preview_request(&preview, "");
    assert!(html.contains("blue:你好"), "{html}");
    assert!(html.contains("/blog/2026/one/index.html"));
    assert!(html.contains("2026-01-02 02:30"));
    assert!(preview_request(&preview, "blog/links/").contains("<b>友链</b>"));
    assert!(preview_request(&preview, "links/").starts_with("HTTP/1.1 404"));
}

#[test]
fn preview_maps_post_assets_and_refreshes_saved_content() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("_config.yml"),
        "theme: ink\nsource_dir: content\npost_asset_folder: true\npermalink: :title/\n",
    )
    .unwrap();
    fs::create_dir(root.join("content/_posts/one")).unwrap();
    fs::write(root.join("content/_posts/one/photo.png"), "photo").unwrap();
    let blog = Blog::open(root).unwrap();
    let path = blog.source.join("_posts/one.md");
    let preview = runtime::Preview::start(&blog, &path).unwrap();
    assert!(preview_request(&preview, "one/photo.png").ends_with("photo"));
    let host = preview
        .url
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_owned();
    drop(preview);
    fs::write(&path, "# 更新后的内容\n\n---\n\n仍然保留分隔线").unwrap();
    let refreshed = runtime::Preview::start(&Blog::open(root).unwrap(), &path).unwrap();
    let html = preview_request(&refreshed, "");
    assert!(html.contains("<h1>更新后的内容</h1>"));
    assert!(html.contains("<hr />"));
    assert!(std::net::TcpStream::connect(&host).is_err());
}

#[test]
fn preview_renders_links_from_theme_generated_page() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir(root.join("themes/ink/scripts")).unwrap();
    fs::write(
        root.join("content/_data/link.yml"),
        "- class_name: 博客\n  link_list:\n    - name: 小王\n      link: https://example.org",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/scripts/links.js"),
        "hexo.extend.generator.register('links', () => ({path: 'link/index.html', layout: 'page', data: {title: '友链'}}));",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/page.ejs"),
        concat!(
            "<h1><%= page.title %></h1>",
            "<% for (const friend of site.data.link[0].link_list) { %>",
            "<a href=\"<%= friend.link %>\"><%= friend.name %></a><% } %>",
            "<span><%= site.pages.length %></span>",
        ),
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|entry| entry.section == Section::Links)
        .unwrap();
    assert!(entry.previewable());
    let preview = runtime::Preview::start(&blog, &entry.path).unwrap();
    assert!(preview.url.ends_with("/link/"), "{}", preview.url);
    let html = preview_request(&preview, "");
    assert!(
        html.contains("<h1>友链</h1><a href=\"https://example.org\">小王</a>"),
        "{html}"
    );
    assert!(html.contains("<span>1</span>"), "{html}");
}

#[test]
fn preview_renders_moments_from_theme_generated_page() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("_config.yml"),
        "theme: ink\nsource_dir: content\nroot: /blog/\n",
    )
    .unwrap();
    fs::create_dir(root.join("content/_data/custom")).unwrap();
    fs::create_dir(root.join("themes/ink/scripts")).unwrap();
    fs::write(
        root.join("content/_data/custom/notes.yaml"),
        "entries:\n  - date: 2026-12-29\n    content: '**近况**'",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/scripts/moments.js"),
        "hexo.extend.generator.register('moments', site => ({path: 'shuo/index.html', layout: 'page', data: {title: '说说', content: hexo.render.renderSync({text: site.data.custom.notes.entries[0].content})}}));",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/page.ejs"),
        "<h1><%= page.title %></h1><%- page.content %><span><%= site.pages.length %></span>",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|entry| entry.section == Section::Moments)
        .unwrap();
    assert!(entry.previewable());
    let preview = runtime::Preview::start(&blog, &entry.path).unwrap();
    assert!(preview.url.ends_with("/blog/shuo/"), "{}", preview.url);
    let html = preview_request(&preview, "");
    assert!(
        html.contains("<h1>说说</h1><p><strong>近况</strong></p>"),
        "{html}"
    );
    assert!(html.contains("<span>1</span>"), "{html}");
}

#[test]
fn preview_renders_footprints_from_theme_generated_page() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir(root.join("themes/ink/scripts")).unwrap();
    fs::write(
        root.join("content/_data/footprints.json"),
        r#"{"entries":[{"date":"2025-08-31","province":"浙江","longitude":120.2,"latitude":30.3}]}"#,
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/scripts/footprints.js"),
        "hexo.extend.generator.register('footprints', site => site.data.footprints && ({path: 'footprint/index.html', layout: 'footprints'}));",
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/footprints.ejs"),
        "<% const point = site.data.footprints.entries[0]; %><%= point.longitude %>,<%= point.latitude %>",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let preview =
        runtime::Preview::start(&blog, &blog.source.join("_data/footprints.json")).unwrap();
    assert!(preview.url.ends_with("/footprint/"));
    assert!(preview_request(&preview, "").contains("120.2,30.3"));
}

#[test]
fn saving_moments_preserves_data_metadata() {
    let dir = fixture();
    let path = dir.path().join("content/_data/shuoshuo.yml");
    let text = "entries:\n  - date: 2026-12-29\n    content: 近况";
    fs::write(&path, text).unwrap();
    let blog = Blog::open(dir.path()).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|entry| entry.section == Section::Moments)
        .unwrap();
    let mut doc = Document::load(entry.clone()).unwrap();
    doc.save(&blog, format!("{text}\n")).unwrap();
    assert_eq!(doc.entry.title, "shuoshuo.yml");
    assert!(doc.entry.date.is_empty());
    assert_eq!(doc.entry.detected, Some(Section::Moments));
}

#[test]
fn preview_reports_template_errors_and_rejects_unsupported_themes() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("themes/ink/layout/post.ejs"),
        "<%= plugin_helper() %>",
    )
    .unwrap();
    let blog = Blog::open(root).unwrap();
    let path = blog.source.join("_posts/one.md");
    let error = runtime::Preview::start(&blog, &path)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("post.ejs"), "{error}");
    assert!(error.contains("plugin_helper"), "{error}");
    fs::rename(
        root.join("themes/ink/layout/post.ejs"),
        root.join("themes/ink/layout/post.pug"),
    )
    .unwrap();
    let error = runtime::Preview::start(&Blog::open(root).unwrap(), &path)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("EJS"), "{error}");
}

#[test]
#[ignore = "installs the Hexo test dependencies; run explicitly in CI"]
fn installed_hexo_previews_drafts_assets_and_deploys_without_changing_the_blog() {
    let dir = fixture();
    let root = dir.path().join("中文 blog with spaces");
    fs::create_dir(&root).unwrap();
    for name in ["content", "scaffolds", "themes"] {
        fs::rename(dir.path().join(name), root.join(name)).unwrap();
    }
    fs::write(
        root.join("_config.yml"),
        concat!(
            "title: 实际 Hexo\ntheme: ink\nsource_dir: content\nroot: /blog/\n",
            "permalink: :title/\npost_asset_folder: true\ndeploy:\n  type: smoke\n",
            "douban:\n  id: 42\n  builtin: true\n  book: {}\n  movie: {title: 电影清单}\n  game: {}\n",
            "theme_config:\n  nav: {color: green, title: 首页, items: [站点]}\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/_config.yml"),
        "nav: {color: red, icon: home, items: [默认]}",
    )
    .unwrap();
    fs::write(
        root.join("_config.ink.yml"),
        "nav: {color: blue, items: [文章]}",
    )
    .unwrap();
    fs::write(root.join("package.json"), r#"{"name":"hexo-regression","version":"1.0.0","private":true,"hexo":{"version":"7.3.0"},"dependencies":{"hexo":"7.3.0","hexo-renderer-ejs":"2.0.0","hexo-renderer-marked":"6.3.0"}}"#).unwrap();
    fs::write(
        root.join("themes/ink/layout/post.ejs"),
        concat!(
            "<!doctype html><h1><%= page.title %></h1>",
            "<nav><%= theme.nav.color %> · <%= theme.nav.title %> · <%= theme.nav.icon %> · ",
            "<%= theme.nav.items.join(',') %></nav><%- page.content %>",
        ),
    )
    .unwrap();
    fs::write(
        root.join("themes/ink/layout/page.ejs"),
        "<!doctype html><h1><%= page.title %></h1><%- page.content %>",
    )
    .unwrap();
    fs::create_dir_all(root.join("content/books")).unwrap();
    fs::write(
        root.join("content/books/index.md"),
        "---\ntitle: 本地书单\n---\n正文",
    )
    .unwrap();
    fs::create_dir_all(root.join("themes/ink/scripts")).unwrap();
    fs::write(
        root.join("themes/ink/scripts/games.js"),
        "hexo.extend.generator.register('games', () => ({path:'games/index.html', layout:'page', data:{title:'插件游戏单', content:'列表'}}))",
    )
    .unwrap();
    let blog = Blog::open(&root).unwrap();
    let nav = "<nav>blue · 首页 · home · 文章</nav>";
    let check_douban = |preview: &runtime::Preview| {
        assert!(preview_request(preview, "blog/books/").contains("本地书单"));
        assert!(preview_request(preview, "blog/games/").contains("<h1>插件游戏单</h1>列表"));
        let movie = preview_request(preview, "blog/movies/");
        assert!(movie.contains("Content-Type: text/html"), "{movie}");
        assert!(
            movie.contains(r#"<h1>电影清单</h1><div id="idouban">"#),
            "{movie}"
        );
        let script = preview_request(preview, "blog/js/douban/preview-movie.js");
        assert!(script.contains("javascript") && script.contains(r#""douban_id":42"#));
    };
    let local = runtime::Preview::start(&blog, &blog.source.join("_posts/one.md")).unwrap();
    assert!(preview_request(&local, "").contains(nav));
    check_douban(&local);
    drop(local);
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::write(
        root.join("scripts/deploy.js"),
        concat!(
            "hexo.extend.deployer.register('smoke', function () {",
            "if (!this.route.list().some(path => path.endsWith('index.html'))) throw Error('没有生成页面');",
            "if (this.theme.config.nav.color !== 'green') throw Error('部署配置优先级错误');",
            "});",
        ),
    )
    .unwrap();
    runtime::install(&blog).unwrap();
    assert!(!runtime::needs_install(&blog));
    let draft = blog.create("草稿预览", "你好 世界", "", true).unwrap();
    fs::write(
        &draft,
        "---\ntitle: 草稿预览\ndate: 2099-01-01 12:00:00\npublished: false\n---\n**真实渲染**",
    )
    .unwrap();
    fs::write(draft.with_extension("").join("photo.txt"), "文章资源").unwrap();
    fs::write(
        blog.source.join("_drafts/hidden.md"),
        "---\ntitle: 其他草稿\n---\n隐藏正文",
    )
    .unwrap();
    fs::create_dir(blog.source.join("_drafts/hidden")).unwrap();
    fs::write(blog.source.join("_drafts/hidden/private.txt"), "隐藏资源").unwrap();
    let original = fs::read_to_string(&draft).unwrap();
    let blog = Blog::open(&root).unwrap();
    let package = fs::read(root.join("package.json")).unwrap();
    let session = runtime::Preview::start(&blog, &draft).unwrap();
    assert!(session.url.contains("/blog/"), "{}", session.url);
    let html = preview_request(&session, "");
    assert!(html.starts_with("HTTP/1.1 200"), "{html}");
    assert!(html.contains(nav), "{html}");
    check_douban(&session);
    assert!(
        html.contains("草稿预览") && html.contains("<strong>真实渲染</strong>"),
        "{html}"
    );
    let asset_url = url::Url::parse(&session.url)
        .unwrap()
        .join("photo.txt")
        .unwrap();
    let asset = preview_request(&session, asset_url.path().trim_start_matches('/'));
    assert!(
        asset.starts_with("HTTP/1.1 200") && asset.contains("文章资源"),
        "{asset}"
    );
    assert!(preview_request(&session, "blog/about/").contains("关于"));
    assert!(preview_request(&session, "blog/hidden/").starts_with("HTTP/1.1 404"));
    assert!(preview_request(&session, "blog/hidden/private.txt").starts_with("HTTP/1.1 404"));
    let host = url::Url::parse(&session.url)
        .unwrap()
        .authority()
        .to_owned();
    drop(session);
    assert!(std::net::TcpStream::connect(host).is_err());
    assert_eq!(fs::read_to_string(&draft).unwrap(), original);
    let post = blog
        .files
        .iter()
        .find(|entry| entry.section == Section::Posts)
        .unwrap()
        .clone();
    runtime::deploy(&blog, post).unwrap();
    assert_eq!(fs::read(root.join("package.json")).unwrap(), package);
    for file in ["public", "db.json", "package-lock.json"] {
        assert!(!root.join(file).exists(), "{file}");
    }
}

#[test]
fn scans_actual_source_and_active_theme() {
    let dir = fixture();
    fs::write(dir.path().join("themes/ink/_config.yml"), "color: blue").unwrap();
    let blog = Blog::open(dir.path()).unwrap();
    assert_eq!(blog.title, "岸边");
    let file = |path: &str| blog.files.iter().find(|f| f.label == path).unwrap();
    assert_eq!(file("content/_posts/one.md").title, "测试文章");
    assert_eq!(file("content/_posts/one.md").date, "2026-12-10");
    assert_eq!(file("content/about/index.md").section, Section::Pages);
    assert_eq!(file("content/_data/site.json").language(), "json");
    assert_eq!(file("_config.ink.yml").language(), "yaml");
    assert_eq!(file("themes/ink/_config.yml").section, Section::Config);
    assert!(!blog.files.iter().any(|f| f.label == "db.json"));
}

#[test]
fn templates_only_list_markdown_scaffolds() {
    let dir = fixture();
    for file in [
        "scaffolds/tag.md",
        "scaffolds/helper.js",
        "themes/ink/main.js",
        "themes/ink/README.md",
    ] {
        fs::write(dir.path().join(file), "").unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    let templates = blog
        .files
        .iter()
        .filter(|f| f.section == Section::Templates)
        .map(|f| f.label.as_str())
        .collect::<Vec<_>>();
    assert_eq!(templates, ["scaffolds/post.md", "scaffolds/tag.md"]);
}

#[test]
fn classifies_layout_only_pages_as_templates() {
    let dir = fixture();
    let long_page = format!("---\nlayout: custom\n---\n{}正文", " ".repeat(16384));
    let cases = [
        (
            "archives/index.md",
            "---\ntitle: 归档\nlayout: archive\n---\n",
            Section::Templates,
        ),
        (
            "categories/index.markdown",
            "---\ntitle: 分类\ntype: categories\nlayout: categories\n---\n",
            Section::Templates,
        ),
        (
            "tags/index.mdown",
            "\u{feff}---\r\ntitle: 标签\r\nlayout: tags\r\n---\r\n",
            Section::Templates,
        ),
        (
            "custom/index.html",
            "title: 定制\nlayout: custom\n---\n \n",
            Section::Templates,
        ),
        ("empty/index.md", "---\ntitle: 空白\n---\n", Section::Pages),
        (
            "standard/index.md",
            "---\nlayout: page\n---\n",
            Section::Pages,
        ),
        ("post/index.md", "---\nlayout: post\n---\n", Section::Pages),
        (
            "unrendered/index.md",
            "---\nlayout: false\n---\n",
            Section::Pages,
        ),
        (
            "literal/index.md",
            "---\nlayout: 'false'\n---\n",
            Section::Pages,
        ),
        (
            "custom-content/index.md",
            "---\nlayout: custom\n---\n正文\n\n---\n",
            Section::Pages,
        ),
        ("long/index.md", long_page.as_str(), Section::Pages),
    ];
    for (name, text, _) in &cases {
        let path = dir.path().join("content").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    for (name, _, expected) in cases {
        let path = blog.source.join(name);
        let entry = blog.files.iter().find(|f| f.path == path).unwrap();
        assert_eq!(entry.section, expected, "{name}");
        assert_eq!(entry.previewable(), expected == Section::Pages, "{name}");
    }
    assert_eq!(blog.templates, ["post.md"]);
}

#[test]
fn reclassifies_layout_pages_on_save() {
    let dir = fixture();
    let mut blog = Blog::open(dir.path()).unwrap();
    let page = blog
        .files
        .iter()
        .find(|f| f.label == "content/about/index.md")
        .unwrap();
    let mut doc = Document::load(page.clone()).unwrap();
    let template = "---\ntitle: 关于\nlayout: custom\n---\n";
    doc.save(&blog, template.into()).unwrap();
    assert_eq!(doc.entry.section, Section::Templates);
    assert_eq!(doc.entry.title, "关于");
    blog = Blog::open(dir.path()).unwrap();
    doc.save(&blog, format!("{template}正文")).unwrap();
    assert_eq!(doc.entry.section, Section::Pages);
    assert!(doc.entry.previewable());
}

#[test]
fn counts_post_categories_once_per_path_and_distinguishes_nested_names() {
    let dir = fixture();
    let source = dir.path().join("content");
    fs::create_dir(source.join("_drafts")).unwrap();
    for (name, header) in [
        ("_posts/two.md", "categories: [旅行, 随笔]"),
        (
            "_posts/three.md",
            "categories: [[旅行, 随笔], [旅行, 照片], 生活]",
        ),
        ("_posts/four.md", "categories:\n  - 生活\n  - 随笔"),
        ("_posts/five.md", "category: 旅行"),
        ("_posts/six.md", "categories: [null, '  ']"),
        ("_drafts/note.md", "categories: 草稿"),
        ("about/index.md", "categories: 旅行"),
    ] {
        fs::write(source.join(name), format!("---\n{header}\n---\n")).unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    let counts = blog.post_categories();
    let travel = PostCategory::Named(vec!["旅行".into()]);
    let notes = PostCategory::Named(vec!["旅行".into(), "随笔".into()]);
    assert_eq!(counts.len(), 6);
    assert_eq!(counts[&travel], 3);
    assert_eq!(counts[&notes], 2);
    assert_eq!(counts[&PostCategory::Named(vec!["生活".into()])], 2);
    assert_eq!(counts[&PostCategory::Uncategorized], 2);
    let titles = |category, query| {
        blog.files
            .iter()
            .filter(|f| f.matches(Section::Posts, category, query))
            .map(|f| f.title.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(Some(&notes), ""), ["three", "two"]);
    assert_eq!(titles(Some(&travel), "two.md"), ["two"]);
    assert!(titles(Some(&travel), "four").is_empty());
    assert_eq!(
        titles(Some(&PostCategory::Uncategorized), "测试"),
        ["测试文章"]
    );
    assert_eq!(titles(None, "").len(), 6);
    assert_eq!(titles(None, "about/index.md"), ["index"]);
}

#[test]
fn refreshes_post_categories_on_save() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let post = blog
        .files
        .iter()
        .find(|f| f.section == Section::Posts)
        .unwrap();
    let mut doc = Document::load(post.clone()).unwrap();
    let category = PostCategory::Named(vec!["随笔".into()]);
    doc.save(&blog, "---\ntitle: 日记\ncategories: 随笔\n---\n".into())
        .unwrap();
    assert!(doc.entry.matches(Section::Posts, Some(&category), "日记"));
    doc.save(&blog, "---\ntitle: 日记\ncategories: []\n---\n".into())
        .unwrap();
    assert!(!doc.entry.matches(Section::Posts, Some(&category), ""));
    assert!(
        doc.entry
            .matches(Section::Posts, Some(&PostCategory::Uncategorized), "")
    );
}

#[test]
fn recognises_renamed_data_files_and_grouped_lists() {
    let dir = fixture();
    let data = dir.path().join("content/_data");
    fs::create_dir(data.join("custom")).unwrap();
    for (file, content) in [
        (
            "custom/notes.yml",
            "author: X\nentries:\n  - date: 2026-12-12 12:30:00\n    content: |\n      第一行\n      第二行",
        ),
        ("local.json", r#"[{"time":"2026-01-01","text":"近况"}]"#),
        (
            "people.yaml",
            "- class_name: 博客\n  link_list:\n    - name: 小王\n      link: https://example.org",
        ),
        (
            "sites.json",
            r#"{"links":[{"name":"小李","url":"https://example.org"}]}"#,
        ),
        (
            "timeline.yaml",
            "- class_name: 随记\n  essay_list:\n    - date: 2026-08-09\n      content: 早安",
        ),
        (
            "web.yml",
            "- title: 博客\n  links:\n    - name: 小张\n      href: https://example.org",
        ),
    ] {
        fs::write(data.join(file), content).unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    let names = |section| {
        blog.files
            .iter()
            .filter(|f| f.section == section)
            .map(|f| f.title.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(Section::Moments),
        ["notes.yml", "local.json", "timeline.yaml"]
    );
    assert_eq!(
        names(Section::Links),
        ["people.yaml", "sites.json", "web.yml"]
    );
    assert!(!names(Section::Config).contains(&"people.yaml"));
}

#[test]
fn only_gallery_details_count_as_albums_when_pages_exist() {
    let dir = fixture();
    let source = dir.path().join("content");
    fs::create_dir(source.join("gallery")).unwrap();
    for (file, content) in [
        (
            "_data/gallery.yml",
            "albums:\n  - title: 随手拍\n    path: /gallery/composition/\n    cover: /cover.jpg",
        ),
        (
            "_data/pictures.json",
            r#"{"gallery":{"albums":[{"name":"花花世界","url":"/gallery/world/"}]}}"#,
        ),
        ("gallery/index.md", "---\ntitle: 相册\n---\n"),
        (
            "gallery/composition.md",
            "---\ntitle: 随手拍\npermalink: /gallery/composition/\n---\n![日落](/sunset.jpg)",
        ),
        ("gallery/world.md", "---\ntitle: 花花世界\n---\n"),
    ] {
        fs::write(source.join(file), content).unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    let albums = blog
        .files
        .iter()
        .filter(|f| f.section == Section::Albums)
        .map(|f| (f.title.as_str(), f.previewable()))
        .collect::<Vec<_>>();
    assert_eq!(albums, [("随手拍", true), ("花花世界", true)]);
    assert!(
        blog.visible_sections()
            .any(|item| item == (Section::Albums, 2))
    );
    let file = |name: &str| blog.files.iter().find(|f| f.label.ends_with(name)).unwrap();
    assert_eq!(file("gallery/index.md").section, Section::Pages);
    assert_eq!(file("gallery.yml").section, Section::Config);
    assert_eq!(file("pictures.json").section, Section::Config);
    let mut doc = Document::load(file("gallery.yml").clone()).unwrap();
    doc.save(&blog, format!("{}\n", doc.saved)).unwrap();
    doc.entry.classify(None);
    assert_eq!(doc.entry.section, Section::Config);
}

#[test]
fn reclassifies_album_data_on_save_and_respects_manual_choices() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let entry = blog.files.iter().find(|f| f.title == "site.json").unwrap();
    let mut doc = Document::load(entry.clone()).unwrap();
    doc.entry.classify(Some(Section::Albums));
    assert_eq!(doc.entry.section, Section::Albums);
    assert!(!doc.entry.previewable());
    doc.save(
        &blog,
        r#"[{"title":"随拍","path":"/gallery/daily/","cover":"/cover.jpg"}]"#.into(),
    )
    .unwrap();
    doc.entry.classify(Some(Section::Config));
    assert_eq!(doc.entry.section, Section::Config);
    doc.entry.classify(None);
    assert_eq!(doc.entry.section, Section::Albums);
    assert_eq!(doc.entry.title, "site.json");
}

#[test]
fn recognises_footprint_data_and_pages() {
    let dir = fixture();
    let source = dir.path().join("content");
    fs::create_dir(source.join("footprint")).unwrap();
    for (file, content) in [
        (
            "_data/footprints.json",
            r#"{"entries":[{"date":"2025-08-31","province":"浙江","city":"杭州","longitude":120.2,"latitude":30.3,"spots":["西湖"]}]}"#,
        ),
        (
            "_data/trips.yml",
            "entries:\n  - date: 2025-08-31\n    description: 旅行\n    city: 北京",
        ),
        ("footprint/index.md", "---\ntitle: 足迹\n---\n"),
    ] {
        fs::write(source.join(file), content).unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    let footprints = blog
        .files
        .iter()
        .filter(|f| f.section == Section::Footprints)
        .map(|f| (f.title.as_str(), f.previewable(), f.preview_route()))
        .collect::<Vec<_>>();
    assert_eq!(
        footprints,
        [
            ("足迹", true, None),
            ("footprints.json", true, Some("footprint/index.html")),
            ("trips.yml", true, Some("footprint/index.html"))
        ]
    );
}

#[test]
fn keeps_unrelated_data_and_broken_files_in_config() {
    let dir = fixture();
    let data = dir.path().join("content/_data");
    for (file, content) in [
        (
            "friends.json",
            r#"{"entries":[{"site":"https://example.org","name":"小王","title":"更新","url":"https://example.org/post","summary":"文章"}]}"#,
        ),
        (
            "footprints.yml",
            "entries:\n  - date: 2025-08-31\n    description: 旅行\n  - city: 北京",
        ),
        ("link_info.yml", "name: 本站\nurl: https://example.org"),
        ("gallery.yml", "menu:\n  - title: 相册\n    path: /photos/"),
        (
            "albums.yml",
            "albums:\n  - title: 未完成\n  - path: /photos/",
        ),
        ("navigation.yml", "menu:\n  - name: 首页\n    url: /"),
        ("shuoshuo.yml", "entries: ["),
    ] {
        fs::write(data.join(file), content).unwrap();
    }
    let blog = Blog::open(dir.path()).unwrap();
    assert!(
        blog.files
            .iter()
            .filter(|f| f.path.starts_with(blog.source.join("_data")))
            .all(|f| f.section == Section::Config)
    );
}

#[test]
fn app_icon_defaults_to_mint_without_losing_other_preferences() {
    for data in [r#"{"dark":true}"#, r#"{"dark":true,"app_icon":"unknown"}"#] {
        let prefs: crate::Preferences = serde_json::from_str(data).unwrap();
        assert_eq!(prefs.dark, Some(true));
        assert_eq!(serde_json::to_value(prefs).unwrap()["app_icon"], "mint");
    }
}

#[test]
fn app_icon_choice_survives_reload() {
    for name in ["mint", "peach", "midnight", "classic"] {
        let prefs: crate::Preferences =
            serde_json::from_value(serde_json::json!({ "app_icon": name })).unwrap();
        assert_eq!(serde_json::to_value(prefs).unwrap()["app_icon"], name);
    }
}

#[test]
fn manual_classification_survives_reload_and_can_revert_without_touching_the_file() {
    let dir = fixture();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("content/_data/site.json");
    let mut prefs = crate::Preferences::default();
    prefs.categories.insert(path.clone(), Section::Moments);
    prefs
        .categories
        .insert(root.join("_config.yml"), Section::Links);
    let mut restored: crate::Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    let mut blog = Blog::open(&root).unwrap();
    let section =
        |blog: &Blog, path: &Path| blog.files.iter().find(|f| f.path == path).unwrap().section;
    restored.apply_categories(&mut blog);
    assert_eq!(section(&blog, &path), Section::Moments);
    assert_eq!(section(&blog, &blog.config), Section::Config);
    assert!(blog.visible_sections().any(|(s, _)| s == Section::Moments));
    restored.categories.remove(&path);
    restored.apply_categories(&mut blog);
    assert_eq!(section(&blog, &path), Section::Config);
    assert!(!blog.visible_sections().any(|(s, _)| s == Section::Moments));
    assert_eq!(fs::read_to_string(path).unwrap(), "{}");
}

#[test]
fn updates_classification_after_editing_without_overriding_a_manual_choice() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|f| f.title == "site.json")
        .unwrap()
        .clone();
    let mut document = Document::load(entry).unwrap();
    document
        .save(
            &blog,
            r#"[{"name":"博客","url":"https://example.org"}]"#.into(),
        )
        .unwrap();
    document.entry.classify(Some(Section::Config));
    assert_eq!(document.entry.section, Section::Config);
    document.entry.classify(None);
    assert_eq!(document.entry.section, Section::Links);
}

#[test]
fn creates_from_scaffold_and_never_clobbers() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let title = "记录: #1 \"冬\"";
    let path = blog.create(title, "First note", "post.md", false).unwrap();
    let content = fs::read_to_string(&path).unwrap();
    let data = front_matter(&content).unwrap();
    assert_eq!(data["title"], title);
    assert_eq!(data["categories"], "随笔");
    assert!(path.ends_with("First-note.md"));
    assert!(
        path.parent()
            .unwrap()
            .parent()
            .unwrap()
            .ends_with("content/_posts")
    );
    assert!(
        blog.create("其他标题", "First note", "post.md", false)
            .is_err()
    );
    assert_eq!(fs::read_to_string(path).unwrap(), content);
}

#[test]
fn draft_assets_move_with_the_post() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let draft = blog.create("草稿", "test", "", true).unwrap();
    fs::create_dir(draft.with_extension("")).unwrap();
    fs::write(draft.with_extension("").join("a.png"), "test").unwrap();
    let published = blog.promote(&draft).unwrap();
    assert!(published.ends_with("_posts/test.md"));
    assert!(published.with_extension("").join("a.png").exists());
    assert!(!draft.exists());
}

#[test]
fn renames_files_without_changing_content_and_moves_post_assets() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    let content = "\u{feff}---\r\ntitle: 测试\r\n---\r\n正文\r\n";
    fs::write(&path, content).unwrap();
    fs::create_dir(path.with_extension("")).unwrap();
    fs::write(path.with_extension("").join("photo.png"), "photo").unwrap();
    let target = blog.rename(&path, "新的文件名").unwrap();
    assert_eq!(target, blog.source.join("_posts/新的文件名.md"));
    assert_eq!(fs::read_to_string(&target).unwrap(), content);
    assert_eq!(
        fs::read_to_string(target.with_extension("").join("photo.png")).unwrap(),
        "photo"
    );
    assert!(!path.exists());
    assert!(!path.with_extension("").exists());
    let reopened = Blog::open(dir.path()).unwrap();
    assert!(reopened.files.iter().any(|entry| entry.path == target));
    assert_eq!(reopened.rename(&target, "新的文件名.md").unwrap(), target);
}

#[test]
fn renames_files_and_post_assets_when_only_the_case_changes() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    let content = fs::read(&path).unwrap();
    fs::create_dir(path.with_extension("")).unwrap();
    fs::write(path.with_extension("").join("photo.png"), "photo").unwrap();
    let target = blog.rename(&path, "ONE.md").unwrap();
    assert_eq!(fs::read(&target).unwrap(), content);
    assert!(target.with_extension("").join("photo.png").is_file());
    let names: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(names.iter().any(|name| name == "ONE.md"));
    assert!(names.iter().any(|name| name == "ONE"));
    assert!(names.iter().all(|name| name != "one.md" && name != "one"));
}

#[test]
fn renaming_rejects_invalid_names_and_preserves_existing_files_and_assets() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    let original = fs::read(&path).unwrap();
    for name in [
        "",
        "..",
        "../outside.md",
        "nested/file.md",
        "nested\\file.md",
        ".hidden.md",
        "invalid?.md",
        "file.txt",
    ] {
        assert!(blog.rename(&path, name).is_err(), "{name}");
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    let target = path.with_file_name("existing.md");
    fs::write(&target, "已有文件").unwrap();
    assert!(blog.rename(&path, "existing.md").is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "已有文件");
    fs::create_dir(path.with_extension("")).unwrap();
    let target_assets = path.with_file_name("occupied");
    fs::create_dir(&target_assets).unwrap();
    fs::write(target_assets.join("photo.png"), "保留资源").unwrap();
    assert!(blog.rename(&path, "occupied.md").is_err());
    assert!(!path.with_file_name("occupied.md").exists());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        fs::read_to_string(target_assets.join("photo.png")).unwrap(),
        "保留资源"
    );
}

#[test]
fn moves_documents_between_sections_with_their_content_and_assets() {
    let dir = fixture();
    let source = dir.path().canonicalize().unwrap().join("content");
    let mut path = source.join("_posts/2026/日记.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = "\u{feff}---\r\ntitle: 日记\r\ncategories: 随笔\r\n---\r\n正文\r\n";
    fs::write(&path, original).unwrap();
    fs::create_dir(path.with_extension("")).unwrap();
    fs::write(path.with_extension("").join("photo.png"), "照片").unwrap();
    for (section, directory) in [
        (Section::Drafts, "_drafts"),
        (Section::Pages, ""),
        (Section::Albums, "gallery"),
        (Section::Footprints, "footprint"),
        (Section::Posts, "_posts"),
    ] {
        let blog = Blog::open(dir.path()).unwrap();
        let target = blog.move_to(&path, section).unwrap();
        assert_eq!(target, source.join(directory).join("2026/日记.md"));
        assert!(!path.exists());
        assert!(!path.with_extension("").exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), original);
        assert_eq!(
            fs::read_to_string(target.with_extension("").join("photo.png")).unwrap(),
            "照片"
        );
        let refreshed = Blog::open(dir.path()).unwrap();
        assert_eq!(
            refreshed
                .files
                .iter()
                .find(|file| file.path == target)
                .unwrap()
                .section,
            section
        );
        path = target;
    }
}

#[test]
fn moving_files_preserves_existing_files_and_asset_directories() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    let original = fs::read(&path).unwrap();
    fs::create_dir(path.with_extension("")).unwrap();
    fs::write(path.with_extension("").join("photo.png"), "原资源").unwrap();
    let target = blog.source.join("_drafts/one.md");
    fs::create_dir(target.parent().unwrap()).unwrap();
    fs::write(&target, "保留文件").unwrap();
    assert!(blog.move_to(&path, Section::Drafts).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_to_string(&target).unwrap(), "保留文件");
    fs::remove_file(&target).unwrap();
    fs::create_dir(target.with_extension("")).unwrap();
    fs::write(target.with_extension("").join("photo.png"), "保留资源").unwrap();
    assert!(blog.move_to(&path, Section::Drafts).is_err());
    assert!(!target.exists());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        fs::read_to_string(path.with_extension("").join("photo.png")).unwrap(),
        "原资源"
    );
    assert_eq!(
        fs::read_to_string(target.with_extension("").join("photo.png")).unwrap(),
        "保留资源"
    );
}

#[test]
fn file_moves_only_accept_compatible_sections() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let data = blog
        .files
        .iter()
        .find(|file| file.label == "content/_data/site.json")
        .unwrap();
    assert!(data.can_move_to(Section::Links));
    assert!(!data.can_move_to(Section::Posts));
    let post = blog
        .files
        .iter()
        .find(|file| file.section == Section::Posts)
        .unwrap();
    assert!(post.can_move_to(Section::Drafts));
    assert!(!post.can_move_to(Section::Config));
    assert!(!post.can_move_to(Section::Posts));
    let mut readonly = post.clone();
    readonly.readonly = true;
    assert!(!readonly.can_move_to(Section::Drafts));
    assert!(blog.move_to(&blog.config, Section::Links).is_err());
    assert!(blog.move_to(&post.path, Section::Config).is_err());
    assert!(blog.move_to(&data.path, Section::Posts).is_err());
    assert!(post.path.is_file());
    assert_eq!(fs::read_to_string(&data.path).unwrap(), "{}");
}

#[test]
fn moving_footprint_pages_accepts_the_plural_directory() {
    let dir = fixture();
    let path = dir.path().join("content/footprints/trip.md");
    fs::create_dir(path.parent().unwrap()).unwrap();
    fs::write(&path, "---\ntitle: 旅行\n---\n正文").unwrap();
    let blog = Blog::open(dir.path()).unwrap();
    let path = path.canonicalize().unwrap();
    let target = blog.move_to(&path, Section::Posts).unwrap();
    assert_eq!(target, blog.source.join("_posts/trip.md"));
    assert!(!path.exists());
}

#[test]
fn deletes_only_the_selected_file() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    fs::create_dir(path.with_extension("")).unwrap();
    let asset = path.with_extension("").join("photo.png");
    fs::write(&asset, "photo").unwrap();
    blog.delete(&path).unwrap();
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(asset).unwrap(), "photo");
    assert!(blog.source.join("about/index.md").is_file());
    assert!(
        Blog::open(dir.path())
            .unwrap()
            .files
            .iter()
            .all(|entry| entry.path != path)
    );
}

#[test]
fn file_operations_protect_the_main_config_and_readonly_files() {
    let dir = fixture();
    let mut blog = Blog::open(dir.path()).unwrap();
    assert!(blog.delete(&blog.config).is_err());
    assert!(blog.rename(&blog.config, "renamed.yml").is_err());
    assert!(blog.config.is_file());
    let path = blog.source.join("_posts/one.md");
    blog.files
        .iter_mut()
        .find(|entry| entry.path == path)
        .unwrap()
        .readonly = true;
    assert!(blog.delete(&path).is_err());
    assert!(blog.rename(&path, "renamed.md").is_err());
    assert!(path.is_file());
    assert!(blog.delete(dir.path()).is_err());
}

#[cfg(unix)]
#[test]
fn file_operations_reject_files_replaced_by_symlinks() {
    let dir = fixture();
    let outside = tempdir().unwrap();
    let outside_file = outside.path().join("outside.md");
    fs::write(&outside_file, "保留内容").unwrap();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&outside_file, &path).unwrap();
    assert!(blog.rename(&path, "renamed.md").is_err());
    assert!(blog.delete(&path).is_err());
    assert_eq!(fs::read_to_string(outside_file).unwrap(), "保留内容");
    assert!(path.is_symlink());
}

#[test]
fn detects_disk_edits_and_preserves_encoding() {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|f| f.section == Section::Posts)
        .unwrap()
        .clone();
    fs::write(&entry.path, "\u{feff}标题\r\n").unwrap();
    let mut doc = Document::load(entry).unwrap();
    doc.save(&blog, "正文\n".into()).unwrap();
    assert_eq!(
        fs::read_to_string(&doc.entry.path).unwrap(),
        "\u{feff}正文\r\n"
    );
    fs::write(&doc.entry.path, "外部修改").unwrap();
    assert!(doc.save(&blog, "本地修改".into()).is_err());
    assert_eq!(fs::read_to_string(doc.entry.path).unwrap(), "外部修改");
}

#[test]
fn blocks_source_and_filename_escape() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("_config.yml"), "source_dir: ../outside").unwrap();
    assert!(Blog::open(root).is_err());
    fs::write(root.join("_config.yml"), "new_post_name: '../../:title.md'").unwrap();
    assert!(
        Blog::open(root)
            .unwrap()
            .create("missing", "", "", false)
            .is_err()
    );
}

#[test]
fn json_reports_common_syntax_errors_and_clears_after_correction() {
    use gpui_kit::component::input::Rope;

    let check = |text: &str| crate::json_diagnostic(text, &Rope::from(text));
    for (text, cause) in [
        ("{name: 1}", "双引号"),
        (r#"{"name" 1}"#, "冒号"),
        (r#"{"a":1 "b":2}"#, "逗号"),
        ("[1 2]", "逗号"),
        (r#"{"a":}"#, "值"),
        ("[1,]", "多余的逗号"),
        (r#"{"a":"未结束"#, "字符串"),
        (r#"{"a":"\q"}"#, "转义"),
        ("[01]", "数字"),
        ("[1\n", "]"),
    ] {
        assert!(check(text).unwrap().message.contains(cause), "{text}");
    }
    assert!(check(r#"{"name": [1e400, "中文", true, null]}"#).is_none());
}

#[test]
fn json_marks_the_offending_character_after_unicode_text() {
    use gpui_kit::component::input::{Position, Rope};

    let text = "{\n  \"标题🌿\": 1,\n}";
    let error = crate::json_diagnostic(text, &Rope::from(text)).unwrap();
    assert_eq!(error.range, Position::new(1, 10)..Position::new(1, 11));
    assert!(error.message.contains("多余的逗号"));
}

#[test]
fn duplicate_line_shortcuts_only_apply_in_the_editor() {
    use gpui::{KeyContext, Keymap, Keystroke};
    use gpui_kit::component::input::CopyLineDown;

    let keymap = Keymap::new(crate::editor_bindings().into());
    let editor = [KeyContext::parse("Input mode=editor").unwrap()];
    let input = [KeyContext::parse("Input").unwrap()];
    for shortcut in ["cmd-d", "ctrl-d"] {
        let keys = [Keystroke::parse(shortcut).unwrap()];
        let (bindings, _) = keymap.bindings_for_input(&keys, &editor);
        assert_eq!(bindings.len(), 1, "{shortcut}");
        assert!(bindings[0].action().partial_eq(&CopyLineDown));
        assert!(keymap.bindings_for_input(&keys, &input).0.is_empty());
    }
}

#[test]
fn application_shortcuts_use_the_platform_modifier() {
    use gpui::{Action, Keymap, Keystroke};

    let keymap = Keymap::new(crate::app_bindings().into());
    let bindings: [(&str, Box<dyn Action>); 8] = [
        (",", Box::new(crate::ShowSettings)),
        ("o", Box::new(crate::OpenFolder)),
        ("n", Box::new(crate::NewArticle)),
        ("s", Box::new(crate::Save)),
        ("enter", Box::new(crate::TogglePreview)),
        ("b", Box::new(crate::ToggleSidebar)),
        ("w", Box::new(crate::Close)),
        ("q", Box::new(crate::Quit)),
    ];
    for (key, action) in bindings {
        let shortcut = format!(
            "{}-{key}",
            if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            }
        );
        let keys = [Keystroke::parse_with_os(&shortcut, gpui::OperatingSystem::Mac).unwrap()];
        let (bindings, _) = keymap.bindings_for_input(&keys, &[]);
        assert_eq!(bindings.len(), 1, "{shortcut}");
        assert!(
            bindings[0].action().partial_eq(action.as_ref()),
            "{shortcut}"
        );
    }
}

#[gpui::test]
fn markdown_lists_continue_and_exit_with_enter(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;

    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let article = blog.source.join("_posts/one.md");
    cx.update(gpui_kit::init);
    let mut workspace = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
        view.update(cx, |this, cx| {
            this.apply_blog(blog, Some(&article), window, cx).unwrap();
        });
        workspace = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let workspace = workspace.unwrap();
    let window: gpui::AnyWindowHandle = window.into();
    for (text, prefix) in [
        ("- 第一项🌿", "- "),
        ("* 第一项", "* "),
        ("- [ ] 待办", "- [ ] "),
        ("- [x] 已完成", "- [ ] "),
        ("* [X] 已完成", "* [ ] "),
        ("- 父项\n  * 子项", "  * "),
    ] {
        window
            .update(cx, |_, window, cx| {
                workspace.update(cx, |this, cx| {
                    this.editor.update(cx, |editor, cx| {
                        editor.set_value(text, window, cx);
                        editor.set_selected_range(text.len()..text.len(), cx);
                        editor.focus(window, cx);
                    });
                });
                window.draw(cx).clear(cx);
            })
            .unwrap();
        cx.simulate_keystrokes(window.into(), "enter");
        let continued = format!("{text}\n{prefix}");
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.editor.read(cx).value().as_str(), continued, "{text}");
            assert_eq!(
                this.editor.read(cx).selected_range(),
                continued.len()..continued.len()
            );
        });
        cx.simulate_keystrokes(window.into(), "enter");
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.editor.read(cx).value().as_str(), format!("{text}\n"));
        });
        window
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(gpui_kit::component::input::Undo), cx);
            })
            .unwrap();
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.editor.read(cx).value().as_str(), continued);
        });
        window
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(gpui_kit::component::input::Undo), cx);
            })
            .unwrap();
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.editor.read(cx).value().as_str(), text);
        });
    }
    for (language, key, readonly, expected) in [
        ("markdown", "shift-enter", false, "- 项目\n"),
        ("yaml", "enter", false, "- 项目\n"),
        ("markdown", "enter", true, "- 项目"),
    ] {
        window
            .update(cx, |_, window, cx| {
                workspace.update(cx, |this, cx| {
                    this.doc.as_mut().unwrap().entry.readonly = readonly;
                    this.editor.update(cx, |editor, cx| {
                        let text = "- 项目";
                        editor.set_highlighter(language, cx);
                        editor.set_value(text, window, cx);
                        editor.set_selected_range(text.len()..text.len(), cx);
                    });
                });
                window.draw(cx).clear(cx);
            })
            .unwrap();
        cx.simulate_keystrokes(window.into(), key);
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.editor.read(cx).value().as_str(), expected);
        });
    }
}

#[test]
fn markdown_list_edits_preserve_text_and_line_endings() {
    for (input, expected) in [
        (
            "# 文章🌿\n\n* 第一|二项\n尾",
            "# 文章🌿\n\n* 第一\n* 二项\n尾",
        ),
        ("- [ ]|", ""),
        ("- 父项\n  * \t| \n尾", "- 父项\n\n尾"),
        ("- 项目\r\n- 待办|", "- 项目\r\n- 待办\r\n- "),
        ("- 项目\r\n- [ ] |\r\n尾", "- 项目\r\n\r\n尾"),
    ] {
        let cursor = input.find('|').unwrap();
        let mut text = input.replace('|', "");
        let (range, replacement) =
            crate::markdown_list_edit(&text, cursor..cursor).unwrap_or_else(|| panic!("{input}"));
        text.replace_range(range, &replacement);
        assert_eq!(text, expected, "{input}");
    }
}

#[test]
fn markdown_list_edits_only_apply_to_list_items() {
    for input in [
        "段落 - 文本|",
        "**粗体**|",
        "---|",
        "* * *|",
        "- - -|",
        "-文本|",
        "+ 项目|",
        "1. 项目|",
        "- |[ ] 待办",
        "-| 项目",
        "```md\n- 示例|\n```",
        "~~~\n* 示例|\n~~~",
        "- 父项\n  ```\n  - 示例|\n  ```",
        "    - 示例|",
        "<pre>\n- 示例|\n</pre>",
        "---\ntags:\n  - 标签|\n---\n正文",
    ] {
        let cursor = input.find('|').unwrap();
        let text = input.replace('|', "");
        assert!(
            crate::markdown_list_edit(&text, cursor..cursor).is_none(),
            "{input}"
        );
    }
    assert!(crate::markdown_list_edit("- 项目", 2..8).is_none());
}

#[gpui::test]
fn platform_shortcuts_work_from_the_focused_editor(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, Focusable};
    use std::{cell::Cell, rc::Rc};

    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let article = blog.source.join("_posts/one.md");
    let original = fs::read_to_string(&article).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(crate::app_bindings());
    });
    let mut workspace = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
        view.update(cx, |this, cx| {
            this.apply_blog(blog, Some(&article), window, cx).unwrap();
            assert!(this.editor.read(cx).focus_handle(cx).is_focused(window));
            this.editor
                .update(cx, |editor, cx| editor.set_value("快捷键保存", window, cx));
            this.doc.as_mut().unwrap().dirty = true;
        });
        workspace = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let window: gpui::AnyWindowHandle = window.into();
    window
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
    assert_eq!(fs::read_to_string(&article).unwrap(), original);
    cx.simulate_keystrokes(
        window.into(),
        if cfg!(target_os = "macos") {
            "cmd-s"
        } else {
            "ctrl-s"
        },
    );
    assert_eq!(fs::read_to_string(article).unwrap(), "快捷键保存");
    let workspace = workspace.unwrap();
    workspace.update(cx, |this, _| this.busy = Some("正在渲染主题"));
    let preview = Rc::new(Cell::new(false));
    let resolved = preview.clone();
    let _subscription = cx.update(|cx| {
        cx.observe_keystrokes(move |event, _, _| {
            if event
                .action
                .as_ref()
                .is_some_and(|action| action.partial_eq(&crate::TogglePreview))
            {
                resolved.set(true);
            }
        })
    });
    cx.simulate_keystrokes(
        window.into(),
        if cfg!(target_os = "macos") {
            "cmd-enter"
        } else {
            "ctrl-enter"
        },
    );
    assert!(preview.get());
    workspace.update(cx, |this, cx| {
        assert_eq!(this.editor.read(cx).value().as_str(), "快捷键保存");
        this.busy = None;
    });
    cx.simulate_keystrokes(
        window.into(),
        if cfg!(target_os = "macos") {
            "cmd-n"
        } else {
            "ctrl-n"
        },
    );
    assert!(workspace.read_with(cx, |this, _| this.composer.is_some()));
}

#[gpui::test]
fn switching_to_drafts_and_pages_selects_the_first_file(cx: &mut gpui::TestAppContext) {
    let dir = fixture();
    fs::create_dir(dir.path().join("content/_drafts")).unwrap();
    let draft_content = "---\ntitle: 草稿\ndate: 2026-12-12 11:30:00\n---\n草稿正文";
    fs::write(dir.path().join("content/_drafts/one.md"), draft_content).unwrap();
    fs::write(
        dir.path().join("content/_drafts/two.md"),
        "---\ntitle: 另一篇草稿\ndate: 2026-12-11 11:30:00\n---\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("content/contact")).unwrap();
    fs::write(
        dir.path().join("content/contact/index.md"),
        "---\ntitle: 联系\n---\n",
    )
    .unwrap();
    let blog = Blog::open(dir.path()).unwrap();
    let first_draft = blog.source.join("_drafts/one.md");
    let first_page = blog.source.join("about/index.md");
    cx.update(gpui_kit::init);
    let workspace = cx
        .add_window(|window, cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
    workspace
        .update(cx, |workspace, window, cx| {
            workspace.blog = Some(blog);
            workspace
                .perform(crate::Op::Section(Section::Posts), window, cx)
                .unwrap();
            assert_eq!(
                workspace.doc.as_ref().unwrap().entry.section,
                Section::Posts
            );
            workspace
                .perform(crate::Op::Section(Section::Drafts), window, cx)
                .unwrap();
            assert_eq!(workspace.section, Section::Drafts);
            assert_eq!(workspace.doc.as_ref().unwrap().entry.path, first_draft);
            assert_eq!(workspace.editor.read(cx).value().as_str(), draft_content);
            workspace
                .perform(crate::Op::Section(Section::Pages), window, cx)
                .unwrap();
            assert_eq!(workspace.section, Section::Pages);
            assert_eq!(workspace.doc.as_ref().unwrap().entry.path, first_page);
            assert_eq!(
                workspace.editor.read(cx).value().as_str(),
                "---\ntitle: 关于\n---\n"
            );
        })
        .unwrap();
}

#[gpui::test]
fn empty_sections_clear_the_open_document(cx: &mut gpui::TestAppContext) {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    cx.update(gpui_kit::init);
    let workspace = cx
        .add_window(|window, cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
    workspace
        .update(cx, |workspace, window, cx| {
            workspace.blog = Some(blog);
            for section in [
                Section::Drafts,
                Section::Moments,
                Section::Links,
                Section::Albums,
                Section::Footprints,
            ] {
                workspace
                    .perform(crate::Op::Section(Section::Posts), window, cx)
                    .unwrap();
                assert_eq!(
                    workspace.doc.as_ref().unwrap().entry.section,
                    Section::Posts
                );
                workspace
                    .perform(crate::Op::Section(section), window, cx)
                    .unwrap();
                assert_eq!(workspace.section, section);
                assert!(
                    workspace.doc.is_none(),
                    "{section:?} kept the previous document"
                );
            }
        })
        .unwrap();
}

#[gpui::test]
fn navigation_tracks_optional_sections_on_save(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, VisualTestContext, px, size};

    cx.update(gpui_kit::init);
    for (width, height) in [(1440., 800.), (390., 600.)] {
        let dir = fixture();
        let blog = Blog::open(dir.path()).unwrap();
        let path = blog.source.join("_data/site.json");
        let mut workspace = None;
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            let view =
                cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
            view.update(cx, |this, cx| {
                this.apply_blog(blog, Some(&path), window, cx).unwrap();
            });
            workspace = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let workspace = workspace.unwrap();
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        for (content, visible) in [
            ("{}", None),
            (
                r#"{"friends":[{"name":"小王","url":"https://example.org"}]}"#,
                Some("section-友链"),
            ),
            (
                r#"[{"date":"2026-08-09","text":"早安"}]"#,
                Some("section-说说"),
            ),
            (
                r#"{"albums":[{"name":"随拍","path":"/photos/"}]}"#,
                Some("section-相册"),
            ),
            (
                r#"[{"date":"2026-08-09","city":"杭州"}]"#,
                Some("section-足迹"),
            ),
            ("[", None),
        ] {
            visual.update(|window, cx| {
                workspace.update(cx, |this, cx| {
                    this.editor
                        .update(cx, |e, cx| e.set_value(content, window, cx));
                    this.doc.as_mut().unwrap().dirty = true;
                    this.save(cx).unwrap();
                });
                window.draw(cx).clear(cx);
            });
            for selector in [
                "section-相册",
                "section-友链",
                "section-说说",
                "section-足迹",
            ] {
                assert_eq!(
                    visual.debug_bounds(selector).is_some(),
                    Some(selector) == visible,
                    "{width} {selector} {content}"
                );
            }
            assert!(visual.debug_bounds("section-草稿").is_some());
        }
    }
}

#[gpui::test]
fn removing_the_last_optional_file_leaves_the_hidden_section(cx: &mut gpui::TestAppContext) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("_config.yml"), "title: 测试").unwrap();
    fs::create_dir_all(dir.path().join("source/footprints")).unwrap();
    fs::write(dir.path().join("source/footprints/index.md"), "足迹").unwrap();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("footprints/index.md");
    cx.update(gpui_kit::init);
    let workspace = cx
        .add_window(|window, cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
    workspace
        .update(cx, |this, window, cx| {
            this.apply_blog(blog, Some(&path), window, cx).unwrap();
            assert_eq!(this.section, Section::Footprints);
            this.perform(crate::Op::Delete(path), window, cx).unwrap();
            this.perform(crate::Op::ConfirmFile, window, cx).unwrap();
            assert_eq!(this.section, Section::Posts);
            assert!(this.doc.is_none());
        })
        .unwrap();
}

#[gpui::test]
fn file_context_menu_targets_the_right_clicked_file(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, Focusable, MouseButton, VisualTestContext, point, px, size};

    cx.update(gpui_kit::init);
    for width in [1440., 1024., 768., 390.] {
        let dir = fixture();
        let blog = Blog::open(dir.path()).unwrap();
        let selected = blog.source.join("_posts/one.md");
        let target = blog.source.join("_posts/other.md");
        fs::write(
            &target,
            "---\ntitle: 另一个文件\ndate: 2026-12-11 11:30:00\n---\n目标内容",
        )
        .unwrap();
        let blog = Blog::open(dir.path()).unwrap();
        let original = fs::read_to_string(&selected).unwrap();
        let mut workspace = None;
        let window = cx.open_window(size(px(width), px(800.)), |window, cx| {
            let view =
                cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
            view.update(cx, |this, cx| {
                this.apply_blog(blog, Some(&selected), window, cx).unwrap();
            });
            workspace = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let workspace = workspace.unwrap();
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        let nav_width = (width * 0.18).round().clamp(164., 226.);
        let sidebar_width = if width < 730. {
            width.min(nav_width + 268.)
        } else {
            nav_width + (width * 0.23).round().clamp(206., 300.)
        };
        let position = point(px(sidebar_width - 20.), px(125.));
        for (keys, rename) in [("down down enter", false), ("down enter", true)] {
            visual.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            visual.simulate_mouse_down(position, MouseButton::Right, Default::default());
            visual.run_until_parked();
            visual.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            visual.simulate_keystrokes(keys);
            visual.update(|window, cx| {
                workspace.update(cx, |this, cx| match this.file_dialog.as_ref() {
                    Some(crate::FileDialog::Rename { entry, name }) if rename => {
                        assert_eq!(entry.path, target, "{width}");
                        assert!(name.read(cx).focus_handle(cx).is_focused(window));
                    }
                    Some(crate::FileDialog::Delete(entry)) if !rename => {
                        assert_eq!(entry.path, target, "{width}");
                    }
                    _ => panic!("Missing file context dialog at width {width}"),
                });
            });
            visual.update(|window, cx| {
                workspace.update(cx, |this, cx| {
                    this.act(crate::Op::Cancel, window, cx);
                    let file = this
                        .blog
                        .as_ref()
                        .unwrap()
                        .files
                        .iter()
                        .find(|file| file.path == selected)
                        .unwrap()
                        .clone();
                    this.select(file, window, cx).unwrap();
                });
            });
            assert!(target.is_file());
            assert_eq!(fs::read_to_string(&selected).unwrap(), original);
        }
    }
}

#[gpui::test]
fn dragging_a_scrolled_file_only_renders_visible_rows_and_keeps_the_grab_position(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{AppContext, MouseButton, ScrollStrategy, VisualTestContext, point, px, size};

    let dir = fixture();
    let original = dir.path().join("content/_posts/other.md");
    fs::write(&original, "---\ntitle: 列表末尾\n---\n目标内容").unwrap();
    let mut blog = Blog::open(dir.path()).unwrap();
    let original = blog.source.join("_posts/other.md");
    let selected = blog.source.join("_posts/one.md");
    let dragged = blog
        .files
        .iter()
        .find(|file| file.path == original)
        .unwrap()
        .clone();
    let template = blog
        .files
        .iter()
        .find(|file| file.path == selected)
        .unwrap()
        .clone();
    blog.files.retain(|file| file.path != original);
    for i in 0..1000 {
        blog.files.push(crate::Entry {
            path: blog.source.join(format!("_posts/virtual-{i:04}.md")),
            label: format!("content/_posts/virtual-{i:04}.md"),
            title: format!("文章 {i}"),
            ..template.clone()
        });
    }
    blog.files.push(dragged);
    let last_row = blog
        .files
        .iter()
        .filter(|file| file.section == Section::Posts)
        .count()
        - 1;
    let target = blog.source.join("_drafts/other.md");
    cx.update(gpui_kit::init);
    let mut workspace = None;
    let window = cx.open_window(size(px(1440.), px(800.)), |window, cx| {
        let view = cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
        view.update(cx, |this, cx| {
            this.apply_blog(blog, Some(&selected), window, cx).unwrap();
        });
        workspace = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let workspace = workspace.unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.update(|window, cx| window.draw(cx).clear(cx));
    assert!(visual.debug_bounds("file-content/_posts/one.md").is_some());
    assert!(
        visual
            .debug_bounds("file-content/_posts/virtual-0999.md")
            .is_none()
    );
    assert!(
        visual
            .debug_bounds("file-content/_posts/other.md")
            .is_none()
    );
    visual.update(|_, cx| {
        workspace.update(cx, |this, cx| {
            this.scroll
                .scroll_to_item_strict(last_row, ScrollStrategy::Top);
            cx.notify();
        });
    });
    visual.update(|window, cx| window.draw(cx).clear(cx));
    assert!(visual.debug_bounds("file-content/_posts/one.md").is_none());
    let source = visual.debug_bounds("file-content/_posts/other.md").unwrap();
    let pointer = visual.debug_bounds("section-草稿").unwrap().center();
    let lifted = source.center() + point(px(15.), px(0.));
    visual.simulate_mouse_move(source.center(), None, Default::default());
    visual.simulate_mouse_down(source.center(), MouseButton::Left, Default::default());
    visual.simulate_mouse_move(lifted, MouseButton::Left, Default::default());
    visual.simulate_mouse_move(pointer, MouseButton::Left, Default::default());
    visual.update(|window, cx| window.draw(cx).clear(cx));
    let preview = visual.debug_bounds("dragged-file").unwrap();
    assert_eq!(preview.origin, pointer - (lifted - source.origin));
    assert_eq!(preview.size, source.size);
    assert!(visual.debug_bounds("file-content/_posts/one.md").is_none());
    visual.simulate_mouse_up(pointer, MouseButton::Left, Default::default());
    assert!(!original.exists());
    assert!(target.is_file());
    workspace.read_with(cx, |this, _| {
        assert_eq!(this.doc.as_ref().unwrap().entry.path, target);
    });
}

#[gpui::test]
fn dragging_files_to_sections_moves_the_dragged_file_and_saves_edits(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{AppContext, MouseButton, VisualTestContext, point, px, size};

    fn drag(visual: &mut VisualTestContext, source: &'static str, target: &'static str) {
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let source = visual.debug_bounds(source).unwrap().center();
        let target = visual.debug_bounds(target).unwrap().center();
        visual.simulate_mouse_move(source, None, Default::default());
        visual.simulate_mouse_down(source, MouseButton::Left, Default::default());
        visual.simulate_mouse_move(
            source + point(px(15.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.simulate_mouse_move(target, MouseButton::Left, Default::default());
        visual.update(|_, cx| assert!(cx.has_active_drag()));
        visual.simulate_mouse_up(target, MouseButton::Left, Default::default());
    }

    cx.update(gpui_kit::init);
    for (width, height) in [(1440., 800.), (390., 600.)] {
        let dir = fixture();
        fs::write(
            dir.path().join("content/_posts/other.md"),
            "---\ntitle: 另一个文件\ndate: 2026-12-11 11:30:00\n---\n目标内容",
        )
        .unwrap();
        let blog = Blog::open(dir.path()).unwrap();
        let selected = blog.source.join("_posts/one.md");
        let original = blog.source.join("_posts/other.md");
        let target = blog.source.join("_drafts/other.md");
        let mut workspace = None;
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            let view =
                cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
            view.update(cx, |this, cx| {
                this.apply_blog(blog, Some(&selected), window, cx).unwrap();
                this.editor.update(cx, |editor, cx| {
                    editor.set_value("原文编辑内容", window, cx);
                });
                this.doc.as_mut().unwrap().dirty = true;
            });
            workspace = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let workspace = workspace.unwrap();
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        drag(&mut visual, "file-content/_posts/other.md", "section-配置");
        assert!(original.is_file());
        assert!(!target.exists());
        workspace.read_with(cx, |this, _| {
            assert_eq!(this.doc.as_ref().unwrap().entry.path, selected);
        });
        drag(&mut visual, "file-content/_posts/other.md", "section-草稿");
        assert!(!original.exists());
        assert_eq!(fs::read_to_string(&selected).unwrap(), "原文编辑内容");
        visual.update(|window, cx| {
            workspace.update(cx, |this, cx| {
                assert_eq!(this.section, Section::Drafts);
                assert_eq!(this.doc.as_ref().unwrap().entry.path, target);
                assert!(this.editor.read(cx).value().contains("目标内容"));
                this.editor.update(cx, |editor, cx| {
                    editor.set_value("移动后继续编辑", window, cx);
                });
                this.doc.as_mut().unwrap().dirty = true;
            });
        });
        drag(&mut visual, "file-content/_drafts/other.md", "section-文章");
        assert!(!target.exists());
        assert_eq!(fs::read_to_string(&original).unwrap(), "移动后继续编辑");
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.section, Section::Posts);
            assert_eq!(this.doc.as_ref().unwrap().entry.path, original);
            assert_eq!(this.editor.read(cx).value().as_str(), "移动后继续编辑");
            assert!(this.autosave.is_none());
        });
    }
}

#[gpui::test]
fn renaming_the_open_file_saves_edits_and_updates_the_workspace(cx: &mut gpui::TestAppContext) {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    let target = path.with_file_name("重命名.md");
    cx.update(gpui_kit::init);
    let workspace = cx
        .add_window(|window, cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
    workspace
        .update(cx, |workspace, window, cx| {
            workspace.apply_blog(blog, Some(&path), window, cx).unwrap();
            workspace.editor.update(cx, |editor, cx| {
                editor.set_value("编辑后的内容", window, cx)
            });
            workspace.doc.as_mut().unwrap().dirty = true;
            workspace
                .perform(crate::Op::Rename(path.clone()), window, cx)
                .unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), "编辑后的内容");
            let Some(crate::FileDialog::Rename { name, .. }) = &workspace.file_dialog else {
                panic!("Missing rename dialog");
            };
            let name = name.clone();
            name.update(cx, |input, cx| input.set_value("重命名.md", window, cx));
            workspace.act(crate::Op::Home, window, cx);
            assert!(!workspace.switching_blog);
            workspace
                .perform(crate::Op::ConfirmFile, window, cx)
                .unwrap();
            assert!(!path.exists());
            assert_eq!(fs::read_to_string(&target).unwrap(), "编辑后的内容");
            assert_eq!(workspace.doc.as_ref().unwrap().entry.path, target);
            assert_eq!(workspace.editor.read(cx).value().as_str(), "编辑后的内容");
            assert!(workspace.file_dialog.is_none());
            assert!(workspace.autosave.is_none());
            workspace
                .editor
                .update(cx, |editor, cx| editor.set_value("继续编辑", window, cx));
            workspace.doc.as_mut().unwrap().dirty = true;
            workspace.save(cx).unwrap();
            assert_eq!(fs::read_to_string(&target).unwrap(), "继续编辑");
            assert!(!path.exists());
        })
        .unwrap();
}

#[gpui::test]
fn deleting_requires_confirmation_and_clears_the_last_document(cx: &mut gpui::TestAppContext) {
    let dir = fixture();
    let blog = Blog::open(dir.path()).unwrap();
    let path = blog.source.join("_posts/one.md");
    cx.update(gpui_kit::init);
    let workspace = cx
        .add_window(|window, cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
    workspace
        .update(cx, |workspace, window, cx| {
            workspace.apply_blog(blog, Some(&path), window, cx).unwrap();
            workspace
                .perform(crate::Op::Delete(path.clone()), window, cx)
                .unwrap();
            assert!(path.is_file());
            assert!(matches!(
                workspace.file_dialog,
                Some(crate::FileDialog::Delete(_))
            ));
            workspace.perform(crate::Op::Cancel, window, cx).unwrap();
            assert!(path.is_file());
            assert!(workspace.file_dialog.is_none());
            workspace.editor.update(cx, |editor, cx| {
                editor.set_value("待删除的内容", window, cx)
            });
            workspace.doc.as_mut().unwrap().dirty = true;
            workspace
                .perform(crate::Op::Delete(path.clone()), window, cx)
                .unwrap();
            workspace
                .perform(crate::Op::ConfirmFile, window, cx)
                .unwrap();
            assert!(!path.exists());
            assert!(workspace.doc.is_none());
            assert!(workspace.autosave.is_none());
            assert!(workspace.file_dialog.is_none());
            assert_eq!(workspace.section, Section::Posts);
            workspace.save(cx).unwrap();
            assert!(!path.exists());
        })
        .unwrap();
}

#[gpui::test]
fn settings_use_a_separate_window(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;

    cx.update(gpui_kit::init);
    let mut workspace = None;
    let parent = cx.add_window(|window, cx| {
        let view = cx.new(|cx| crate::Workspace::new(crate::Preferences::default(), window, cx));
        workspace = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let workspace = workspace.unwrap();
    for _ in 0..2 {
        parent
            .update(cx, |_, window, cx| {
                workspace.update(cx, |_, cx| crate::ui::open_settings(window, cx));
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 2);
    }
    let settings = cx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != parent.window_id())
        .unwrap();
    settings
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_action(Box::new(crate::Close), cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.windows(), vec![parent.into()]);
}

#[test]
fn markdown_code_blocks_highlight_their_language() {
    use gpui_kit::component::{
        highlighter::{HighlightTheme, SyntaxHighlighter},
        input::Rope,
    };

    crate::init_editor_languages();
    for (language, code, token, scope) in [
        ("php", "class Shape {}", "class", "keyword"),
        ("php", "<?php class Shape {}", "class", "keyword"),
        ("bash", "if true; then echo 'hello'; fi", "if", "keyword"),
        ("shell", "if true; then echo 'hello'; fi", "if", "keyword"),
        ("python", "def hello():\n    return 42", "def", "keyword"),
        ("java", "class Shape {}", "class", "keyword"),
        ("go", "package main", "package", "keyword"),
        ("ts", "const value: number = 42;", "const", "keyword"),
        ("javascript", "const value = 42;", "const", "keyword"),
        (
            "vue",
            "<template><p>Hello</p></template>",
            "template",
            "tag",
        ),
    ] {
        let text = format!("# Article\n\n```{language}\n{code}\n```\n");
        let offset = text.find(code).unwrap() + code.find(token).unwrap();
        let mut highlighter = SyntaxHighlighter::new("markdown");
        highlighter.update(None, &Rope::from(text.as_str()), None);
        for theme in [
            HighlightTheme::default_light(),
            HighlightTheme::default_dark(),
        ] {
            let actual = highlighter
                .styles(&(0..text.len()), theme.as_ref())
                .into_iter()
                .find(|(range, _)| range.contains(&offset))
                .and_then(|(_, style)| style.color);
            assert_eq!(
                actual,
                theme.style.syntax.style(scope).unwrap().color,
                "{language}: {code}"
            );
        }
    }
}

#[test]
fn counts_mixed_text_without_metadata() {
    assert_eq!(word_count("---\ntitle: 排除\n---\n# 你好 Hexo 7!"), 4);
}

#[test]
fn git_changes_mark_only_inserted_and_replaced_lines() {
    use crate::changes::{LineChange, line_changes};
    use similar::DiffTag;

    let text = "甲\n新🌿\n尾\n增加\n";
    assert_eq!(
        line_changes("甲\n旧\n尾\n", text),
        vec![
            LineChange {
                range: "甲\n".len().."甲\n新🌿\n".len(),
                kind: DiffTag::Replace,
            },
            LineChange {
                range: "甲\n新🌿\n尾\n".len()..text.len(),
                kind: DiffTag::Insert,
            },
        ]
    );
    assert_eq!(
        line_changes("", text),
        vec![LineChange {
            range: 0..text.len(),
            kind: DiffTag::Insert,
        }]
    );
}

#[test]
fn git_changes_keep_deletions_at_their_line_boundaries() {
    use crate::changes::{LineChange, line_changes};
    use similar::DiffTag;

    for (baseline, text, offsets) in [
        ("删\n保留\n末尾", "保留\n", vec![0, "保留\n".len()]),
        ("甲\n乙\n丙\n", "甲\n丙\n", vec!["甲\n".len()]),
        ("全部删除", "", vec![0]),
    ] {
        assert_eq!(
            line_changes(baseline, text),
            offsets
                .into_iter()
                .map(|offset| LineChange {
                    range: offset..offset,
                    kind: DiffTag::Delete,
                })
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn git_changes_clear_on_undo_and_detect_the_final_newline() {
    use crate::changes::{LineChange, line_changes};
    use similar::DiffTag;

    for text in ["", "正文🌿", "正文\n"] {
        assert!(line_changes(text, text).is_empty());
    }
    assert_eq!(
        line_changes("正文", "正文\n"),
        vec![LineChange {
            range: 0.."正文\n".len(),
            kind: DiffTag::Replace,
        }]
    );
}

#[test]
fn git_changes_support_carriage_return_line_endings() {
    use crate::changes::{LineChange, line_changes};
    use similar::DiffTag;

    for newline in ["\n", "\r\n", "\r"] {
        let baseline = ["甲", "旧", "尾"].join(newline);
        let text = ["甲", "新🌿", "尾"].join(newline);
        let start = "甲".len() + newline.len();
        assert_eq!(
            line_changes(&baseline, &text),
            vec![LineChange {
                range: start..start + "新🌿".len() + newline.len(),
                kind: DiffTag::Replace,
            }]
        );
    }
}

#[test]
fn theme_reveal_expands_from_opposite_corners() {
    use crate::ui::theme_strips;
    use gpui::{point, size};

    let viewport = size(8, 6);
    for dark in [true, false] {
        assert_eq!(theme_strips(viewport, dark, 0.).count(), 1);
        assert_eq!(theme_strips(viewport, dark, 1.).count(), 0);
        let midpoint = theme_strips(viewport, dark, 0.5).collect::<Vec<_>>();
        let covered = |x, y| {
            let pixel = if dark {
                point(x, 5 - y)
            } else {
                point(7 - x, y)
            };
            midpoint.iter().any(|strip| strip.contains(&pixel))
        };
        assert!(!covered(0, 0));
        assert!(!covered(3, 3));
        assert!(covered(4, 3));
        assert!(covered(7, 5));
    }
}

#[test]
fn about_window_centres_on_the_workspace_and_stays_on_screen() {
    use gpui::{Bounds, point, px, size};
    let screen = Bounds::new(point(px(0.), px(24.)), size(px(1440.), px(820.)));
    let about = crate::ui::about_bounds(screen, Some(screen));
    assert_eq!(about.size, size(px(440.), px(198.)));
    assert_eq!(about.center(), screen.center());

    let narrow = Bounds::new(screen.origin, size(px(360.), px(480.)));
    let about = crate::ui::about_bounds(narrow, Some(screen));
    assert_eq!(about.origin.x, screen.origin.x);
    assert_eq!(about.center().y, narrow.center().y);
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn git_fixture() -> (TempDir, TempDir) {
    let dir = fixture();
    let root = dir.path().canonicalize().unwrap();
    let remote = tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "--initial-branch=hexo"]);
    git(&root, &["init", "--initial-branch=hexo"]);
    for (name, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        git(&root, &["config", name, value]);
    }
    git(&root, &["add", "_config.yml"]);
    git(&root, &["commit", "-m", "Initial site"]);
    git(
        &root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    git(&root, &["push", "--set-upstream", "origin", "hexo"]);
    (dir, remote)
}

#[test]
fn git_changes_read_committed_text_without_trimming_or_using_the_index() {
    let (dir, _remote) = git_fixture();
    let root = dir.path().canonicalize().unwrap();
    let name = "content/_posts/空 格 [1].md";
    let path = root.join(name);
    fs::write(&path, "\u{feff}  正文🌿  \r\n\r\n").unwrap();
    git(&root, &["add", "--", name]);
    git(&root, &["commit", "-m", "Add post"]);
    fs::write(&path, "暂存的正文").unwrap();
    git(&root, &["add", "--", name]);
    fs::write(&path, "自动保存的正文").unwrap();
    assert_eq!(
        runtime::head_content(&root, &path).as_deref(),
        Some("  正文🌿  \n\n")
    );
}

#[test]
fn git_changes_survive_saving_and_clear_after_committing() {
    use crate::changes::line_changes;

    let (dir, _remote) = git_fixture();
    let root = dir.path().canonicalize().unwrap();
    let name = "content/_posts/one.md";
    git(&root, &["add", name]);
    git(&root, &["commit", "-m", "Add post"]);
    let blog = Blog::open(&root).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|f| f.path == root.join(name))
        .unwrap();
    let mut doc = Document::load(entry.clone()).unwrap();
    let baseline = runtime::head_content(&root, &doc.entry.path).unwrap();
    let text = format!("{}\n新增正文\n", doc.saved);
    assert!(!line_changes(&baseline, &text).is_empty());
    doc.save(&blog, text).unwrap();
    assert!(!doc.dirty);
    assert!(!line_changes(&baseline, &doc.saved).is_empty());
    assert_eq!(
        runtime::head_content(&root, &doc.entry.path),
        Some(baseline)
    );
    git(&root, &["add", name]);
    git(&root, &["commit", "-m", "Update post"]);
    assert!(
        line_changes(
            &runtime::head_content(&root, &doc.entry.path).unwrap(),
            &doc.saved
        )
        .is_empty()
    );
}

#[test]
fn git_changes_treat_new_files_as_added_and_ignore_parent_repositories() {
    let dir = fixture();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("content/_posts/one.md");
    assert_eq!(runtime::head_content(&root, &path), None);
    git(&root, &["init", "--initial-branch=hexo"]);
    assert_eq!(runtime::head_content(&root, &path), Some(String::new()));
    assert_eq!(runtime::head_content(&root.join("content"), &path), None);
    assert_eq!(
        runtime::head_content(&root, &root.parent().unwrap().join("outside.md")),
        None
    );
    let (dir, _remote) = git_fixture();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("content/_posts/one.md");
    assert_eq!(runtime::head_content(&root, &path), Some(String::new()));
}

#[test]
fn pull_times_out_stops_the_remote_transport_and_allows_retrying() {
    use std::{
        io::Read,
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };

    let (dir, remote) = git_fixture();
    let root = dir.path().canonicalize().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    git(
        &root,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("http://{address}/repo.git"),
        ],
    );
    git(&root, &["config", "http.proxy", ""]);
    let server = thread::spawn(move || {
        let start = Instant::now();
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(start.elapsed() < Duration::from_secs(5));
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("{error}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buffer = [0; 4096];
        loop {
            match socket.read(&mut buffer) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::BrokenPipe
                            | std::io::ErrorKind::NotConnected
                    ) =>
                {
                    return true;
                }
                Err(_) => return false,
            }
        }
    });
    let head = git(&root, &["rev-parse", "HEAD"]);
    let start = Instant::now();
    let error = runtime::pull_with_timeout(&root, Duration::from_secs(1)).unwrap_err();
    let elapsed = start.elapsed();
    let disconnected = server.join().unwrap();
    assert!(error.to_string().contains("拉取更新超时"), "{error:#}");
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
    assert!(disconnected, "Git transport was left running");
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    git(
        &root,
        &[
            "remote",
            "set-url",
            "origin",
            remote.path().to_str().unwrap(),
        ],
    );
    runtime::pull(&root).unwrap();
}

#[test]
fn pull_preserves_git_errors_and_local_changes() {
    let (dir, _remote) = git_fixture();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("content/_posts/one.md");
    fs::write(&path, "本地未提交的内容").unwrap();
    let missing = url::Url::from_file_path(root.join("missing-remote.git")).unwrap();
    git(&root, &["remote", "set-url", "origin", missing.as_str()]);
    let head = git(&root, &["rev-parse", "HEAD"]);
    let status = git(&root, &["status", "--porcelain"]);
    let error = runtime::pull(&root).unwrap_err();
    assert!(
        error.to_string().contains("missing-remote.git"),
        "{error:#}"
    );
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&root, &["status", "--porcelain"]), status);
    assert_eq!(fs::read_to_string(path).unwrap(), "本地未提交的内容");
}

#[test]
fn publishes_only_current_file_and_fast_forwards_a_second_checkout() {
    let (dir, remote) = git_fixture();
    let root = dir.path().canonicalize().unwrap();
    let other = tempdir().unwrap();
    git(
        other.path(),
        &["clone", remote.path().to_str().unwrap(), "."],
    );
    git(&root, &["add", "_config.ink.yml"]);
    let blog = Blog::open(&root).unwrap();
    let entry = blog
        .files
        .iter()
        .find(|f| f.section == Section::Posts)
        .unwrap()
        .clone();
    let plan = PushPlan::load(&blog, &entry).unwrap();
    assert_eq!(plan.selected_count(), 1);
    runtime::push(&blog, entry, plan).unwrap();
    assert_eq!(
        git(&root, &["diff", "--cached", "--name-only"]),
        "_config.ink.yml"
    );
    runtime::pull(&other.path().canonicalize().unwrap()).unwrap();
    assert!(other.path().join("content/_posts/one.md").is_file());
    assert!(!other.path().join("_config.ink.yml").exists());
    assert!(runtime::pull(&root.join("content")).is_err());
}

#[test]
fn pushes_checked_files_together_without_the_current_file_or_other_staged_changes() {
    let (dir, remote) = git_fixture();
    let root = dir.path();
    let image = "content/_posts/封面 [1].png";
    fs::write(root.join(image), [0, 255]).unwrap();
    fs::write(root.join(".gitignore"), "db.json\n").unwrap();
    git(root, &["add", "_config.ink.yml"]);
    let blog = Blog::open(root).unwrap();
    let current = blog
        .files
        .iter()
        .find(|f| f.section == Section::Posts)
        .unwrap();
    let mut plan = PushPlan::load(&blog, current).unwrap();
    assert!(!plan.files.iter().any(|f| f.path == Path::new("db.json")));
    for file in &mut plan.files {
        file.selected =
            file.path == Path::new(image) || file.path == Path::new("content/about/index.md");
    }
    assert_eq!(plan.selected_count(), 2);
    runtime::push(&blog, current.clone(), plan).unwrap();
    assert_eq!(git(remote.path(), &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(
        git(
            remote.path(),
            &[
                "-c",
                "core.quotePath=false",
                "ls-tree",
                "-r",
                "--name-only",
                "HEAD"
            ]
        ),
        format!("_config.yml\n{image}\ncontent/about/index.md")
    );
    assert_eq!(
        git(root, &["diff", "--cached", "--name-only"]),
        "_config.ink.yml"
    );
}

#[test]
fn push_requires_a_selection_or_an_existing_local_commit() {
    let (dir, remote) = git_fixture();
    let root = dir.path();
    let blog = Blog::open(root).unwrap();
    let current = blog.files.iter().find(|f| f.path == blog.config).unwrap();
    let plan = PushPlan::load(&blog, current).unwrap();
    assert!(!plan.can_push());
    assert!(runtime::push(&blog, current.clone(), plan).is_err());
    git(root, &["add", "content/_data/site.json"]);
    git(root, &["commit", "-m", "Pending"]);
    let plan = PushPlan::load(&blog, current).unwrap();
    assert_eq!(plan.ahead, 1);
    assert!(plan.can_push());
    runtime::push(&blog, current.clone(), plan).unwrap();
    assert_eq!(git(remote.path(), &["log", "-1", "--format=%s"]), "Pending");
}

#[test]
fn pushes_selected_deletions_and_keeps_unselected_index_changes() {
    let (dir, remote) = git_fixture();
    let root = dir.path();
    git(root, &["add", "content/about/index.md", "_config.ink.yml"]);
    git(root, &["commit", "-m", "Track files"]);
    git(root, &["push"]);
    fs::remove_file(root.join("content/about/index.md")).unwrap();
    fs::write(root.join("_config.ink.yml"), "color: red").unwrap();
    git(root, &["add", "_config.ink.yml"]);
    let blog = Blog::open(root).unwrap();
    let current = blog
        .files
        .iter()
        .find(|file| file.path == blog.config)
        .unwrap();
    let mut plan = PushPlan::load(&blog, current).unwrap();
    for file in &mut plan.files {
        file.selected = file.path == Path::new("content/about/index.md");
    }
    runtime::push(&blog, current.clone(), plan).unwrap();
    assert_eq!(
        git(
            remote.path(),
            &["ls-tree", "--name-only", "HEAD", "content/about/index.md"]
        ),
        ""
    );
    assert_eq!(
        git(remote.path(), &["show", "HEAD:_config.ink.yml"]),
        "color: blue"
    );
    assert_eq!(
        git(root, &["diff", "--cached", "--name-only"]),
        "_config.ink.yml"
    );
}

#[test]
fn allows_selecting_unchanged_draft_assets_and_only_moves_checked_files_in_git() {
    let (dir, remote) = git_fixture();
    let root = dir.path();
    let blog = Blog::open(root).unwrap();
    let draft = blog.create("草稿", "draft", "", true).unwrap();
    let assets = draft.with_extension("");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("cover.png"), "cover").unwrap();
    fs::write(assets.join("other.png"), "other").unwrap();
    git(root, &["add", "content/_drafts"]);
    git(root, &["commit", "-m", "Save draft"]);
    git(root, &["push"]);
    let blog = Blog::open(root).unwrap();
    let current = blog.files.iter().find(|file| file.path == draft).unwrap();
    let mut plan = PushPlan::load(&blog, current).unwrap();
    assert!(
        plan.files
            .iter()
            .any(|file| file.path == Path::new("content/_drafts/draft/cover.png"))
    );
    for file in &mut plan.files {
        file.selected = file.path == Path::new("content/_drafts/draft.md")
            || file.path == Path::new("content/_drafts/draft/cover.png");
    }
    let path = runtime::push(&blog, current.clone(), plan).unwrap();
    assert!(path.ends_with("_posts/draft.md"));
    assert_eq!(
        git(
            remote.path(),
            &["ls-tree", "-r", "--name-only", "HEAD", "content"]
        ),
        "content/_drafts/draft/other.png\ncontent/_posts/draft.md\ncontent/_posts/draft/cover.png"
    );
    assert_eq!(
        git(root, &["diff", "--name-only"]),
        "content/_drafts/draft/other.png"
    );
    assert!(root.join("content/_posts/draft/other.png").exists());
}

#[test]
fn rejects_a_push_plan_if_another_commit_was_created() {
    let (dir, remote) = git_fixture();
    let root = dir.path();
    let blog = Blog::open(root).unwrap();
    let current = blog
        .files
        .iter()
        .find(|file| file.section == Section::Posts)
        .unwrap();
    let plan = PushPlan::load(&blog, current).unwrap();
    git(root, &["add", "_config.ink.yml"]);
    git(root, &["commit", "-m", "Another commit"]);
    assert!(runtime::push(&blog, current.clone(), plan).is_err());
    assert_eq!(git(remote.path(), &["rev-list", "--count", "HEAD"]), "1");
}
