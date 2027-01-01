![banner](https://bee-reg-ab.imagency.cn/mr/202612/12/6b1cd34d300cc.png)


<div align="center">
基于 Rust 的跨平台浏览器

大小不到 20MB, 但功能一点不少

[下载正式版](https://github.com/haitang000/RoveBrowser/releases/latest) · [官网](https://rove.haitang000.cn) 

</div>

## 先看重点

- **🏷 工作区和标签**：有了工作区和标签, 从此告别混乱。工作、娱乐都分开。
- **👀 分屏浏览和 Peek**：通过分屏浏览和 Peek, 您可以大大减少标签页的切换次数, 提高效率
- **📚 阅读模式**：从此告别广告打扰, 专心阅读
- **📦 导入**：可从 Edge、Chrome、Firefox、Brave、Vivaldi、Opera 直接导入书签和历史*, 一切都是那么熟悉
- **🤖 Agent 友好**：Windows 版内置 [Rove MCP](docs/MCP.md)，可让 Claude Desktop、Cursor、VS Code 和 Codex 操作获授权的当前标签页。

> [!IMPORTANT]
> Windows 版可在欢迎引导或「设置 → 密码」中打开 Edge 密码管理器。确认 Edge 个人资料后导出密码，回到 Rove 选择「导入密码文件…」。也支持其他浏览器导出的 CSV。文件含明文密码，确认导入成功后请删除。

## 安装与使用

### Windows

从 [GitHub Releases](https://github.com/haitang000/RoveBrowser/releases/latest) 或 [Google Drive](https://drive.google.com/drive/folders/1hYoAFwP02rbliWrFX5KZDLuMABKy5TC5) 下载适合你的版本。Rove 支持 Windows 10/11 x64，也支持能运行 x64 应用的 Windows ARM64 设备。

- **安装版（推荐）**：双击 `*-setup.exe`，按提示安装，无需管理员权限。如果缺少 WebView2 运行时，安装程序会联网下载。当前安装包尚未签名。
- **便携版**：先确认已安装 Microsoft Edge WebView2 Evergreen Runtime，再解压 ZIP，双击 `Rove.exe`。

安装版和便携版默认共用同一份用户数据。数据保存在程序目录之外，卸载或升级时会保留。

在资源管理器中右键点击本地 `.html` 或 `.htm` 文件，选择“打开方式” → “Rove”。选择“始终”后即可双击打开。便携版可手动选择解压后的 `Rove.exe`，也可以把文件拖到程序图标上。

### Linux x64

1. 安装 GTK 3 和 WebKitGTK 4.1（引擎版本 2.40 或更高）。便携包基于 Debian 12（glibc 2.36）构建。

   | 发行版 | 安装运行库 |
   | --- | --- |
   | Debian / Ubuntu | `sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0` |
   | Fedora | `sudo dnf install gtk3 webkit2gtk4.1` |
   | Arch Linux | `sudo pacman -S --needed gtk3 webkit2gtk-4.1` |

2. 打开 [GitLab 流水线](https://git.fuckanthropic.today/haitang000/RoveBrowser/-/pipelines)，进入 `main` 最近一次成功流水线的 `linux-package` 任务，下载 `.tar.gz` 便携包和对应的 `.sha256` 文件，放在同一目录。
3. 在该目录打开终端，把下面的「版本号」换成文件名中的实际版本号。校验通过后，命令会解压并启动 Rove。

   ```sh
   name="Rove-版本号-linux-x64"
   sha256sum -c "$name.tar.gz.sha256" &&
     tar -xzf "$name.tar.gz" &&
     "./$name/rove"
   ```

## 开发

### 准备环境

两个平台都需要 Node.js 22.12 或更高版本和 Rust stable。直接使用发行版无需安装这些工具。

**Windows** 需要 WebView2 运行时、Rust MSVC 工具链、Visual Studio Build Tools 的「使用 C++ 的桌面开发」组件和 Windows SDK。

**Linux** 支持 X11 和 Wayland。按发行版安装构建依赖。

| 发行版 | 安装命令 |
| --- | --- |
| Debian / Ubuntu | `sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev` |
| Fedora | `sudo dnf install gcc gcc-c++ make pkgconf-pkg-config gtk3-devel webkit2gtk4.1-devel` |
| Arch Linux | `sudo pacman -S --needed base-devel pkgconf gtk3 webkit2gtk-4.1` |

### 从源码启动

在仓库根目录运行以下命令。若要隔离日常浏览数据，请先将环境变量 `ERA_DATA_DIR` 指向单独的目录。

```sh
npm ci
npm run native:dev
```

修改前端后，重新运行 `npm run native:dev`。只预览界面时可用 `npm run dev`，再打开终端显示的地址。预览模式无法测试外部网页或原生功能。

### 构建与打包

运行 `npm run native:build` 构建发布版。可执行文件位于 `native/target/release/`，Windows 下为 `rove.exe`，Linux 下为 `rove`。

| 打包目标 | 操作 |
| --- | --- |
| Windows 便携版 | 构建发布版后，在 PowerShell 运行 `.\scripts\package.ps1` |
| Windows 安装版 | 安装 [Inno Setup 6](https://jrsoftware.org/isinfo.php)，运行 `npm run installer` |
| Linux x64 便携版 | 运行 `npm run build`，再运行 `bash scripts/package-linux.sh` |

打包结果均保存在 `release/`。

### 测试

```sh
npm run build       # 检查 TypeScript 并构建前端
npm test            # 运行单元测试
npm run test:e2e    # 使用本机 Microsoft Edge 测试界面
cargo test --manifest-path native/Cargo.toml -- --test-threads=1
```

在 Windows 上测试原生功能时，先构建前端，再运行以下命令。

```powershell
cargo build --manifest-path native/Cargo.toml
npm run test:native
```

其他专项测试见 [package.json](package.json) 中的 `test:native:*` 脚本。测试范围和已知问题见[验证记录](docs/VALIDATION.md)。

## 许可证与致谢

Rove 采用 [Apache License 2.0](LICENSE)，界面和交互设计参考了 Zigzag。第三方组件的来源和许可见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 和 [licenses/](licenses/)。

- 欢迎各位大佬 `Star` 😍
