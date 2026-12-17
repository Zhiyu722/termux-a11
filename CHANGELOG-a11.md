# 变更说明（本仓库：Zhiyu722/termux-a11）

## a11.9 · 修复 dpkg 依赖并兼容已有安装

- bootstrap 不再带入依赖 clang 的可选 dpkg 索引工具；旧安装会在首次启动时自动移除损坏的可选包。
- 遇到 kernel.org 下载 libiconv 超时后，bootstrap 构建改用 GNU 官方下载源，并保留上游 SHA256 校验。

## a11.8 · 修复 bootstrap 中 dpkg-perl 未满足依赖

- 自定义 bootstrap 不再安装可选的 dpkg-perl / dpkg-scanpackages 仓库索引工具，避免它们引入未安装的 clang 依赖和完整编译工具链。
- GitHub Actions 增加 bootstrap 包状态检查，防止这两个可选包再次以“已安装”状态进入 APK。

## a11.7 · 加快首次启动与 bootstrap 安装

- 内置 bootstrap 压缩包改为从 native 内存直接流式读取，避免安装时先复制约 110 MB 到 Java 堆，降低启动期间的内存峰值和垃圾回收停顿。
- 解压读取缓冲区和目标文件写入缓冲区扩大到 64 KiB，减少小块 I/O 调用。
- GitHub Actions 增加 app:testDebugUnitTest，覆盖新的 bootstrap 流式读取测试。

本仓库基于官方 [termux/termux-app](https://github.com/termux/termux-app) 的 `master` 分支（含 `v0.119.0-beta.3` 之后的全部上游修复），在其之上叠加下列定制改动。

## a11.6 · Rust 终端核心

- 包名为 `com.zhiyu.termux`，与原版 Termux 并存。ARM64 预发布包与 a11.5 的调试签名一致。
- 终端解析、屏幕缓冲、键盘编码、子进程和伪终端读写使用 Rust。Android 界面、绘图和输入法继续使用 Java。
- 启动时先显示界面，首次打开侧栏再加载控件。保留中文输入、两排功能键和 Coolapk@Zhiyu722 欢迎信息。
- 输入在后台写入终端，每个会话最多排队 16 MiB。超过限制会提示并拒绝整次写入。

## 相对官方 v0.119.0-beta.3 / v0.118.0 的改动

### 1. 修复 Android 11+ 无法访问 `/sdcard`

`app/src/main/java/com/termux/app/TermuxActivity.java`

- 首次启动时自动检测并申请存储权限，不再依赖用户手动执行 `termux-setup-storage`。
- **Android 11–13**：申请 legacy 的 `READ/WRITE_EXTERNAL_STORAGE`（普通权限弹框，可直接点「允许」），
  授予后即可完整访问 `/sdcard`。
- **Android 14+**：legacy 权限只能拿到「照片/音乐/视频」粒度授权，因此改为申请
  「所有文件访问」`MANAGE_EXTERNAL_STORAGE`，并实际校验 `/storage/emulated/0` 能否列出目录。
- 判定逻辑见 `hasStorageAccessPermission()` / `shouldPrioritizeManageExternalStoragePermission()`。

### 2. 移植 v0.119.0-beta.3 的存储权限新逻辑（上游 8cdeb552）

`termux-shared/src/main/java/com/termux/shared/android/PermissionUtils.java`

- `checkAndRequestLegacyOrManageExternalStoragePermission()` 与
  `checkAndRequestLegacyOrManageExternalStoragePermissionIfPathOnPrimaryExternalStorage()`
  新增 `prioritizeManageExternalStoragePermission` 参数。
- 该参数为 `true` 且系统为 Android 11+ 时，强制走 `MANAGE_EXTERNAL_STORAGE` 分支。
- 修复点：Android 14 上 `targetSdkVersion=28` 时，申请 legacy `WRITE_EXTERNAL_STORAGE` 只会弹出
  「照片/音乐/视频」细粒度授权，实际上拿不到 `/sdcard` 的文件读写；同时 `MANAGE_EXTERNAL_STORAGE`
  还能授权 Android 12+ 上 USB OTG 等可移动卷（`/mnt/media_rw/XXXX-XXXX`）。
- `TermuxActivity.requestStoragePermission()` 调用处传 `true`，即 Android 11+ 优先申请「所有文件访问」。

### 3. 独立软件包目录

内置环境按 `/data/data/com.zhiyu.termux/files/usr` 构建。首次安装时，`TermuxInstaller` 在 `$PREFIX/etc/apt/sources.list` 写入说明。使用 `pkg install` 前需配置为此路径构建的软件源。

### 4. 新增「保持屏幕常亮」设置项

- `app/src/main/res/xml/termux_terminal_view_preferences.xml`：设置 → Termux → 终端视图，新增
  *Keep Screen On* 开关。
- `app/src/main/java/com/termux/app/fragments/settings/termux/TerminalViewPreferencesFragment`（同文件的
  `TerminalViewPreferencesDataStore`）：读写已有偏好 `screen_always_on`。
- `app/src/main/java/com/termux/app/terminal/TermuxTerminalViewClient.java`：`onResume()` 时重新应用该设置，改完开关回到终端立即生效。
- 原有的长按终端 → 右键菜单里的 *Keep screen on* 开关仍然可用，两者共用同一偏好。

### 5. 版本号

`app/build.gradle`：`versionCode 1029` / `versionName "0.119.0-beta.3-a11.6"`。

### 6. bootstrap 变体版本区间校验（移植自 beta 分支 `46cd5143`）

- `app/build.gradle`：新增 `bootstrapMinSdk` / `bootstrapMinRelease` / `bootstrapMaxSdk` / `bootstrapMaxRelease`，
  并按变体决定构建用的 `minSdkVersion`：
  - `apt-android-7` → `minSdk 24`（Android 7.0+）
  - `apt-android-5` → `minSdk 21`、`maxSdk 23`（Android 5.0–6.0）
  同时通过 `buildConfigField` 把区间写进 `BuildConfig`。
- `TermuxInstaller.setupBootstrapIfNeeded()`：安装 bootstrap 前调用
  `checkIfMinOrMaxSdkVersionIsIncompatible()`，设备 Android 版本超出该变体支持区间时
  直接弹出明确提示（“此 APK 变体支持 Android 7.0+，你的设备是 x.x”）并退出，
  而不是等 bootstrap 解压后出现难以定位的链接错误、`pkg` 全线失败。
- 效果：把 `apt-android-7` 的包装到 Android 5/6 上会在安装阶段就被系统拒绝；
  万一绕过（如侧载老包），运行时也会给出人话提示。

### 7. 后台保活修复（`v0.119.0-beta.3-a11.2`，2026-11-03）

问题：Termux 挂到后台一段时间后，正在跑的项目（会话/子进程）被自动退出。

- `app/src/main/java/com/termux/app/TermuxService.java`
  - `onDestroy()`：**移除**了 `if (!mWantsToStop) killAllTermuxExecutionCommands()`。
    之前只要服务被系统意外停掉（国产 ROM 后台清理、`stopService` 等），就会把你正在跑的
    所有会话直接 SIGKILL，这就是「项目自动退出」的直接原因。现在系统停服务不再杀会话，
    进程随 app 进程一起存活；用户主动点通知栏 `Exit` 仍会走 `actionStopService()` 正常清理，
    不会泄漏。
  - `onStartCommand()`：`START_NOT_STICKY` → `START_STICKY`。服务被杀后系统会自动重建，
    重新进入前台服务状态并显示通知，而不是彻底静默死亡。
- `app/src/main/java/com/termux/app/TermuxActivity.java` + 偏好 + 文案
  - **首次进入 app 自动弹窗**「允许 Termux 在后台运行？」，
    点 **Allow** 按钮直接拉起系统「忽略电池优化」授权页（`ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`），
    点 *Not now* 关闭。只弹一次（`ignore_battery_optimizations_requested` 偏好），不会反复骚扰；
    若用户已在系统里把 Termux 加入后台白名单，则不再弹窗。
  - 新增字符串：`battery_optimization_dialog_title/message/positive/negative`。
  - 新增偏好键：`TermuxPreferenceConstants.TERMUX_APP.KEY_IGNORE_BATTERY_OPTIMIZATIONS_REQUESTED`，
    读写方法在 `TermuxAppSharedPreferences`。

> 说明：Android 12+ 的 *phantom process killer* 不在 app 权限范围内，若在后台跑大量子进程
> （如 proot 容器）仍被杀，需要 adb/shell 侧关闭：
> `settings put global settings_enable_monitor_phantom_procs false`。

### 8. 彻底移除 app 内的 stop 路径 + 运行期间自动持锁（`v0.119.0-beta.3-a11.3`，2026-11-04）

`v0.119.0-beta.3-a11.2` 返测后反馈「还是会 stop」，说明只改 `onDestroy()` 不够：服务自身仍有
「没事就自己停掉」的代码，而服务一停，进程就从 `FOREGROUND_SERVICE` 掉回 cached，进而被系统的
cached-app freezer / phantom process killer 冻住或杀掉，会话里的项目也就跟着停。

- `TermuxService.updateNotification()`
  - **删除**了「没有会话且没有 wakelock 就 `requestStopService()`」的分支。
    现在 app 只有在用户主动点通知栏 **Exit**（`ACTION_STOP_SERVICE`，会显式置 `mWantsToStop`
    并清理会话）时才停服务；其余任何路径都不会自己停。前台服务（常驻通知）因此覆盖 app 的
    整个生命周期，进程始终处于 `FOREGROUND_SERVICE` 状态，不会被当作 cached 进程冻结。
- `TermuxService` 自动保活锁
  - 新增 `syncKeepAliveWakeLock()`：只要有会话/任务在跑，就自动持有 `PARTIAL_WAKE_LOCK` +
    `WIFI_MODE_FULL_HIGH_PERF`，最后一个会话/任务退出时自动释放。屏息/锁屏时内核不会把 app
    进程挂起（国产 ROM 上「挂后台一会儿就停」的典型机制）。
  - 自动持锁**不会**弹「忽略电池优化」系统对话框（只有用户手动点通知栏里的 Wakelock 才弹）；
    用户仍可从通知栏手动释放锁。
  - `actionAcquireWakeLock()` 拆成 `acquireWakeLocks(boolean requestBatteryOptimizationWhitelist)`，
    供手动/自动两条路径复用。
- 版本 `versionCode 1029` / `versionName 0.119.0-beta.3-a11.3`。

> 仍有系统层限制：Android 12+ 的 phantom process killer、厂商「后台高耗电/自启动」管理不在
> app 权限内。测试机若仍被杀，请在系统设置里同时放行「自启动」「后台高耗电/允许后台活动」，
> 并在最近任务里锁定 Termux；有 adb/root 时再执行
> `settings put global settings_enable_monitor_phantom_procs false`。

## 已包含的上游新版能力（`v0.119.0-beta.3` 及之后）

- 存储权限迁移到 `MANAGE_EXTERNAL_STORAGE`（见上）。
- bootstrap 第二阶段脚本（`termux-bootstrap-second-stage.sh`）、bootstrap 打包为 `libtermux-bootstrap.so`。
- Android 16 / Android 16 QPR1 兼容（`hiddenapibypass` 6.1）、`serialVersionUID` 崩溃修复。
- 终端 Sixel 图形支持、CSI 窗口/单元格像素尺寸上报、`Share selected text`、AutoFill 改进。
- 工具链升级：AGP 8.13.2 / Gradle 9.2.1 / compileSdk 36 / NDK 29。

## 构建

[GitHub Actions](.github/workflows/zhiyu_build.yml) 运行 Rust 和 Java 测试，检查 ARM64 原生库的 JNI 接口，再上传 `termux-zhiyu-arm64-apk`。从 [Releases](https://github.com/Zhiyu722/termux-a11/releases) 可以下载已发布的 APK。
