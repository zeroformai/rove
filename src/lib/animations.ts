import type { Settings } from "./settings";

// IDs are persisted in native sessions and used as tokens in data-animations-off.
export const animationGroups = [
  ["侧栏与工作区", [
    ["sidebarSlide", "侧栏展开与收起"],
    ["sidebarBlur", "侧栏收放时模糊网页"],
    ["sidebarResize", "拖动侧栏时缩放和回弹"],
    ["sidebarDensity", "侧栏密度变化"],
    ["spaceName", "工作区名称与图标缩放"],
    ["favorites", "常用网站布局调整"],
    ["spaceSwitch", "工作区切换"],
    ["frame", "窗口背景渐变"],
    ["spaceEditor", "工作区编辑器滑动"],
    ["spaceScroll", "侧栏滚动时淡化和模糊"],
    ["spaceTheme", "主题面板弹出"],
    ["spaceEffects", "主题效果展开与收起"],
    ["spaceIcons", "工作区图标与选择器动画"],
  ]],
  ["标签页与拖放", [
    ["tabLayout", "水平与垂直标签页切换"],
    ["tabSwitch", "切换标签页"],
    ["tabEnter", "标签页插入"],
    ["tabLeave", "标签页移除"],
    ["tabMove", "标签页重新排列"],
    ["tabTilt", "拖动标签页时倾斜"],
    ["tabShape", "拖动标签页时变形"],
    ["tabDrop", "松开标签页时归位"],
    ["tabAge", "标签页标题与图标淡化"],
    ["clearTabs", "清理按钮淡入淡出"],
    ["tabPreview", "标签页悬停预览淡入淡出"],
    ["tabSnapshot", "预览缩略图展开"],
    ["folderEditor", "文件夹编辑器弹出"],
    ["folderColor", "文件夹颜色选中效果"],
  ]],
  ["导航与加载", [
    ["navigation", "导航按钮按压反馈"],
    ["reload", "刷新图标旋转"],
    ["addressLoading", "地址栏加载进度"],
    ["tabLoading", "加载时标签页图标闪烁"],
    ["page", "内置页面切换"],
    ["settingsPane", "设置页面切换"],
    ["history", "历史记录展开箭头旋转"],
    ["find", "页内查找栏显示与隐藏"],
    ["peek", "快速预览打开与关闭"],
    ["peekLoading", "快速预览加载提示"],
    ["screenshot", "网页截图飞入预览"],
  ]],
  ["分屏与窗口", [
    ["splitEnter", "进入分屏"],
    ["splitExit", "退出分屏"],
    ["splitSwap", "交换分屏位置"],
    ["splitResize", "拖动分隔条时缩放和回弹"],
    ["splitDrop", "拖放分屏提示展开"],
    ["splitControls", "分屏控制菜单弹出"],
    ["splitToolbar", "分屏工具栏淡入淡出"],
    ["windowControls", "窗口按钮移动"],
  ]],
  ["菜单与提示", [
    ["browserMenu", "浏览器菜单弹出"],
    ["contextMenu", "右键菜单弹出"],
    ["command", "命令面板显示与隐藏"],
    ["commandResults", "命令结果高度变化"],
    ["desk", "标签页总览淡入淡出"],
    ["permission", "权限请求弹出"],
    ["toast", "提示消息滑入与滑出"],
    ["tooltip", "提示气泡缩放"],
    ["errorShake", "错误提示抖动"],
    ["hover", "按钮悬停时变色"],
    ["press", "按下时缩放"],
    ["toggle", "设置开关滑动"],
  ]],
  ["新标签页与引导", [
    ["widgetLayout", "小组件重新排列"],
    ["widgetPlace", "添加小组件时飞入"],
    ["widgetPanel", "小组件面板滑动"],
    ["widgetBoard", "编辑背景淡入淡出"],
    ["widgetTools", "小组件工具栏淡入淡出"],
    ["greeting", "欢迎语书写"],
    ["onboarding", "初始设置步骤切换"],
  ]],
  ["下载、扩展与更新", [
    ["downloads", "下载面板弹出"],
    ["downloadProgress", "下载进度条"],
    ["extensions", "扩展菜单弹出"],
    ["extensionPage", "扩展菜单页面切换"],
    ["extensionDialog", "扩展对话框高度变化"],
    ["extensionProgress", "扩展安装进度条"],
    ["updateNotice", "更新提示展开与收起"],
    ["updateProgress", "更新进度环"],
    ["updateCheckmark", "更新进度环变为对勾"],
    ["spinner", "等待图标旋转"],
  ]],
  ["媒体播放", [
    ["mediaCard", "播放卡片出现与移除"],
    ["mediaDetails", "播放详情展开与收起"],
    ["mediaTitle", "播放标题滚动"],
    ["mediaGlow", "封面背景流动"],
    ["mediaNotes", "音符飘动"],
  ]],
  ["阅读模式", [
    ["reader", "阅读模式淡入淡出"],
    ["readerReveal", "段落依次显示"],
    ["readerImages", "阅读图片渐显"],
    ["readerStyle", "阅读排版与配色过渡"],
    ["readerOptions", "阅读样式菜单弹出"],
    ["readerChoice", "阅读选项和字号切换"],
  ]],
] as const;

export type AnimationId = (typeof animationGroups)[number][1][number][0];
export type AnimationOverrides = Partial<Record<AnimationId, boolean>>;
export const animationIds = animationGroups.flatMap(([, rows]) => rows.map(([id]) => id));
const fullOnly = new Set<AnimationId>(["tabSwitch", "tabTilt", "sidebarResize"]);

export function animationEnabled(settings: Settings, id: AnimationId): boolean {
  return settings.animationOverrides[id] ?? (!fullOnly.has(id) || settings.sidebarResizeAnimation === "full");
}

export function animationOverridesFor(value: unknown): AnimationOverrides {
  const result: AnimationOverrides = {};
  if (value && typeof value === "object") {
    const saved = value as AnimationOverrides;
    for (const id of animationIds) {
      if (typeof saved[id] === "boolean") result[id] = saved[id];
    }
  }
  return result;
}
