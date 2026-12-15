# MyPhoto

一个专为摄影师打造的桌面照片管理工具，基于 Tauri 2 + Vue 3 + Rust 构建，支持 Windows 和 macOS 双平台。

![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS-lightgrey.svg)
![Tauri](https://img.shields.io/badge/Tauri-2.13-FFC131?logo=tauri)
![Vue](https://img.shields.io/badge/Vue-3.5-4FC08D?logo=vue.js)
![Tailwind](https://img.shields.io/badge/Tailwind-4.3-06B6D4?logo=tailwindcss)

## ✨ 功能特性

### 📁 Explorer 式高效浏览
- **网格 + 文件夹混合浏览**：展示直属子文件夹封面与照片计数，顶部面包屑路径栏支持快速跳级与返回
- **智能分组**：自动合并同名压缩图（JPG/PNG）与 RAW/无损文件（RAF/DNG/TIFF/BMP），追踪全组文件路径
- **弹性网格与虚拟滚动**：缩略图随窗口宽度自适应填满，支持鼠标拖拽框选、Shift/Ctrl 多选与批量删除

### 🖼️ 大图查看与 HDR 工作流
- **高清预览与格式切换**：支持 JPG/RAW 快速切换，GPU 加速光标中心缩放与拖拽，自动预加载相邻照片
- **Ultra HDR 显示与转换**：支持识别与原生显示 Gain Map HDR（ISO 21496-1 / Ultra HDR），支持将 TIF/BMP 批量转换为 Ultra HDR JPG（内置 Lightroom 标定高光曲线与并行编码）
- **后台任务进度浮层**：批量转换 HDR、批量写 EXIF 均在后台并发执行并实时反馈进度

### 📊 专业 EXIF 管理
- **按需详情浮层**：右侧照片信息卡片按需展开（`i` 键切换），展示拍摄时间、相机品牌/型号、镜头、焦距、快门、光圈、ISO、GPS 与分辨率
- **批量编辑与星级评分**：支持批量写入 EXIF / GPS 及 `0-5` 快捷键打分，自动同步同组文件并完整保留 Ultra HDR MPF 结构

### ⚡ 高性能底层架构
- **自定义二进制媒体协议（`thumb://` / `photo://`）**：零 Base64、零 IPC 事件风暴，由 WebView 按视口优先级异步调度
- **二级持久化缩略图缓存**：字节受限内存 LRU + 持久化磁盘分片缓存 + `fast_image_resize` SIMD 缩放，二次打开目录秒级出图
- **单次文件头元数据解析**：JPEG 单次文件打开同时提取 EXIF、尺寸与 HDR 标记，单句柄流式解析 RAF/DNG/BMP

## 🛠️ 技术栈

| 层级 | 技术 |
|------|------|
| 前端框架 | Vue 3.5 + TypeScript 5.9 |
| 桌面框架 | Tauri 2.13 |
| 构建工具 | Vite 7 + Tailwind CSS 4 |
| UI 组件 | shadcn-vue (Reka UI) + Lucide Icons |
| 图像处理 | Rust `image` + `fast_image_resize` (SIMD) + `rayon` |
| EXIF 处理 | `kamadak-exif` 0.6 + 自研无损 JPEG/MPF/RAF/TIFF/DNG 写入器 |

## 🚀 快速开始

### 环境要求
- [Node.js](https://nodejs.org/) 20+
- [Rust](https://www.rust-lang.org/) 1.87+（Rust 2024 edition）
- [pnpm](https://pnpm.io/) 10+

### 安装与运行

```bash
# 安装前端依赖
pnpm install

# 启动开发服务器
pnpm tauri dev

# 构建生产安装包
pnpm tauri build
```

## ⌨️ 快捷键

| 快捷键 | 功能 |
|--------|------|
| `←` / `→` | 切换上一张 / 下一张照片 |
| `0-5` | 为当前照片组打分（0 = 清除评分，同步写入组内文件） |
| `i` | 展开 / 收起右侧照片信息面板 |
| `Delete` | 删除当前选中照片（支持多选，移至回收站） |
| `Ctrl/Cmd + A` | 全选当前目录照片 |
| `Esc` | 优先收起照片信息面板，或退出大图查看模式 |
