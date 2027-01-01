# Rove MCP

Windows 版 Rove 内置本地 stdio MCP 服务。客户端通过 `Rove.exe --mcp` 启动服务，操作网页时需要打开对应资料的 Rove 窗口。无需安装 Node.js 或开启 Chrome DevTools MCP。

每次启动 Rove 时，浏览器都会自动重建本地 MCP 监听，即使未配置自动授权网站。仍在运行的 stdio 服务会在下次调用时连接新窗口。重启后，手动共享需要重新授权，已保存的网站规则继续生效。

从包含此修复的版本发起内置更新时，Rove 会保留各客户端的 stdio 进程和通信管道。更新期间网页工具可能暂时不可用，窗口重新打开后可直接再次调用，无需重启 AI 客户端。已被旧版更新程序关闭的连接仍需在客户端重新连接一次。

## 连接客户端

在「设置 → AI Agent」选择「复制提示词」，粘贴给可信的 Agent。提示词包含本机程序和资料目录的绝对路径。支持配置 MCP 的 Agent 可以用它添加 Rove，已有配置的 Agent 可以直接检查连接。复制提示词不会授予网页访问权。

也可以进入「设置 → AI Agent → 手动配置客户端」，复制对应的配置。合并时保留已有的其他服务。

| 客户端 | 配置格式 | 配置文件 |
| --- | --- | --- |
| Claude Desktop | JSON `mcpServers` | `%APPDATA%\Claude\claude_desktop_config.json` |
| Cursor | JSON `mcpServers` | `~/.cursor/mcp.json` |
| VS Code | JSON `servers` | `.vscode/mcp.json` |
| Codex | TOML `[mcp_servers.rove]` | `~/.codex/config.toml` 或项目的 `.codex/config.toml` |

如果文件里已有其他服务，只合并 `rove` 条目。重新加载客户端后，在 MCP 工具列表中查找 `rove_shared_tab`。其他支持 stdio 的客户端也可以使用复制结果中的 `command` 和 `args`。旧参数 `--codex-mcp` 仍然有效。

## 检查连接

让 Agent 调用 `rove_status`，例如传入 `{"agent":"Codex","action":"检查连接"}`。成功时返回 `connected: true`、浏览器版本 `browserVersion` 和 MCP 进程版本 `helperVersion`，不读取标签页信息，也不会授予网站访问权。「设置 → AI Agent」会显示本次启动以来最近一次检查成功的时间和 Agent 自报名称。

旧版 MCP 进程也能连接新版浏览器。若版本不一致、工具列表中没有 `rove_frames`，或 `rove_fill` 不接受 `frame` 参数，请比对客户端的 `command` 和当前浏览器「设置 → AI Agent」中生成的程序路径。若仍指向旧安装包，改用当前版本的路径，保留原资料目录并重新启动 MCP 客户端。较早的版本没有 `helperVersion` 字段，可通过 MCP 的 `initialize` 响应查看 `serverInfo.version`。

如果提示 Rove 不可用，请打开对应资料的浏览器窗口，等待启动完成后再检查。若 `rove_shared_tab` 返回 `tab_not_shared`，说明连接已建立，只需授权目标网页。所有工具调用都要提供 `agent` 和 `action`，操作说明中请勿包含敏感数据。

## 授权与使用

复制配置不会授予网站访问权。打开 HTTP(S) 网页，等加载完成后在浏览器菜单选择「允许 MCP 使用此标签页」。同一份 Rove 资料下的 MCP 客户端共用授权，包括升级前已保存的网站规则。只连接可信的客户端。

每次调用这些工具都需要传入 `agent`（显示名称，最多 32 个字符）和 `action`（当前操作，最多 80 个字符）。两个字段都不能为空，也不能包含换行或控制字符。更新 Rove 后请重启 MCP 客户端以刷新工具定义。名称和操作由客户端自报，会直接显示在网页上，请勿写入秘密或表单值。

例如，调用 `rove_shared_tab` 时可传入以下参数。

```json
{"agent":"ChatGPT","action":"查看当前标签页"}
```

网页上的提示层不会拦截鼠标或键盘输入。点击或填写时，光标先移向目标，随后 Rove 再次检查授权和元素状态。启用减少动态效果时光标直接定位。连续 15 秒没有新调用，提示层和徽标会自动隐藏，共享权限保持不变。

操作期间按 Esc 可以停止共享。停止共享后，Agent 不能自行开页，直到你切换标签页或重新授权。手动共享需要重新授权。自动授权的标签页会暂停访问并返回 `agent_cancelled`，切换到其他标签再切回来即可恢复。

需要新开网页时，Agent 可以直接调用 `rove_open_tab`，无需先共享其他标签页。例如：

```json
{"url":"https://example.com/","agent":"ChatGPT","action":"打开示例网页"}
```

Rove 会在当前工作区新建并选中标签页，返回新标签页的 `id`。只接受不含账号密码的 HTTP(S) 网址，黑名单中的目标不能打开。新标签页不会继承旧标签页的手动授权。打开后调用 `rove_shared_tab`，核对返回的 ID；如果提示 `tab_not_shared`，请在已打开的页面手动授权，不要重复开页。跳转后按实际网站检查访问权限。

操作现有页面时，先调用 `rove_shared_tab` 获取当前获授权的标签页 ID，再调用 `rove_snapshot` 读取主文档。`rove_click` 和 `rove_fill` 使用最近一次快照中的元素编号，`rove_scroll` 按像素滚动页面。`rove_options` 列出下拉框选项，必要时通过 `offset` 分页；`rove_select` 选择返回的选项编号，多选框可传空数组清除选择。`rove_key` 向页面或指定元素发送按键，可带 `ctrl`、`alt`、`meta`、`shift` 修饰键。

需要查看布局、图片或图表时，调用 `rove_screenshot`，例如 `{"id":"从 rove_shared_tab 获取的 ID","agent":"ChatGPT","action":"查看图表"}`。它只截取当前共享网页的可见区域，不截取桌面或其他标签页，也不会保存文件或写入剪贴板。可见内容可能包含敏感信息。截图以 MCP `image` 内容块返回（JPEG，最大 1280 × 960、300 KiB），需要支持图片的客户端。图片可能经过缩放，操作元素时仍请使用 `rove_snapshot`。

`rove_frames` 列出嵌入页面及其 frame 引用。把同一个 `frame` 传给 `rove_snapshot` 和后续的 `rove_click`、`rove_fill`、`rove_scroll`、`rove_options`、`rove_select` 或 `rove_key`。若提示 `frame_not_visible`，请在网页内还原被隐藏的应用窗口，再用 `rove_frames` 获取引用并重新读取快照。若提示 `stale_frame`，请重新获取引用。`rove_drag` 仍作用于顶层视口，使用 CSS 像素坐标。起点和终点都必须位于视口内。页面变化或滚动后请重新获取快照。

可从菜单选择「停止与 MCP 共享」。切换或关闭标签页、跨源导航、退出 Rove 也会结束手动共享。自动授权可在「设置 → AI Agent」管理，只适用于当前标签页。黑名单始终优先，域名规则包括子域名。

Windows 版 Rove 最小化时会为当前获授权的标签页保留原有视口。MCP 可以继续读取、填写、点击、拖动和滚动，无需还原窗口。手动共享和自动授权均适用。最小化不会暂停授权，若要停止操作，请停止共享或移除自动授权。网页自身仍可能暂停后台活动。

若页面暂时不可见，MCP 会在执行操作前自动重试，最多额外等待约 2 秒。获取标签信息和快照时，页面仍在加载也会重试。每次重试都会重新检查授权。若仍提示 `tab_not_visible`，请还原 Rove 窗口、关闭遮罩或 Peek 预览，确认目标页为当前标签，再获取标签信息和新快照。

## 开发验证

在 Windows 上构建 Debug 程序后运行 `npm run test:native:mcp`。测试使用临时资料和本地测试网页。
