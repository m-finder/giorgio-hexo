# Giorgio Hexo

面向 Hexo 博客的桌面编辑器，支持文章与草稿管理、Markdown 编辑和本地主题预览。

Windows、macOS 和 Linux 的主题预览均显示在应用内，支持刷新、调整窗口大小和返回编辑。
预览不会启动外部浏览器；加载失败时会在应用内显示错误，并提供重试。

- Windows：需要 Microsoft Edge WebView2 Runtime，预览数据保存在当前用户的本地应用数据目录。
- macOS：使用系统自带的 WKWebView。
- Linux：需要 GTK 3 和 WebKitGTK 4.1，窗口使用 X11；Wayland 桌面需要启用 XWayland。
  Debian/Ubuntu 可安装 `libgtk-3-0 libwebkit2gtk-4.1-0 xwayland`。

## 界面预览

### 文章编辑

![文章列表与 Markdown 编辑界面](assets/screenshots/editor.jpg)

### Giorgio 主题预览

以下截图使用本地 Giorgio 主题和示例文章，通过内置 EJS 引擎渲染，未安装 Hexo。

![免安装 Hexo 的 Giorgio 主题预览](assets/screenshots/preview.jpg)

## 不安装 Hexo，如何预览？

内置预览无需安装 Node.js、Hexo 或博客的 npm 依赖，但需要先准备好本地主题源码。
目前仅支持 EJS 主题，部分 Hexo 插件、Node.js 模块和样式预处理功能无法在内置预览中运行。

以 Giorgio 主题为例：

1. 将主题源码下载或克隆到博客的 `themes/giorgio/`，确保其中包含 `layout/` 模板目录及主题静态资源。
2. 在博客根目录的 `_config.yml` 中设置 `theme: giorgio`。
3. 在应用中选择“文件 → 打开博客目录…”（`⌘O`），打开博客根目录。
4. 选择文章，点击“预览”或按 `⌘Enter`。主题下载完成后，已打开的博客需重新载入。

```text
my-blog/
├── _config.yml
├── source/
│   └── _posts/
│       └── hello.md
└── themes/
    └── giorgio/
        ├── _config.yml
        ├── layout/
        │   └── post.ejs
        └── source/
```

`themes/` 下的主题文件夹名称必须与 `theme` 配置一致。设置 `theme: giorgio` 时，
应放在 `themes/giorgio/`，不要保留为 `themes/hexo-theme-giorgio/`。

## 主题会从哪里读取？

程序根据博客配置中的 `theme`，按以下顺序查找包含 `layout/` 的主题目录：

| 顺序 | 路径（相对于博客根目录） | Giorgio 示例 |
| --- | --- | --- |
| 1 | `themes/<主题名>/` | `themes/giorgio/` |
| 2 | `node_modules/hexo-theme-<主题名>/` | `node_modules/hexo-theme-giorgio/` |
| 3 | `../hexo-theme-<主题名>/` | 博客同级的 `hexo-theme-giorgio/` |

因此，主题也可以独立放在博客的同级目录，无需复制到博客内部。
程序不会根据主题名称自动下载主题；本地找不到主题时，仍可编辑文章，预览会提示找不到主题。

## “安装依赖”会安装什么？

“安装依赖”会在博客目录中执行 `npm install`，安装该博客 `package.json` 声明的依赖，
并尝试补齐检测到的 EJS 或 Pug 渲染器。依赖安装在博客的 `node_modules/` 中。

- 如果声明了 `hexo`，就会安装 Hexo。
- 如果声明了 `hexo-theme-giorgio`，就会安装该主题；未声明的主题不会自动下载。
- 如果只想使用内置 EJS 预览，准备好本地主题即可，无需点击“安装依赖”。

博客缺少 Hexo 或所需模板渲染器时，程序使用内置 EJS 预览；这些依赖齐全时，
程序会调用该博客自己的 Hexo 环境进行预览。
