# termux-a11 修复记录（2026-10-24）

仓库：https://github.com/Zhiyu722/termux-a11 （fork 自 termux/termux-app）
本地工作副本：`/root/termux-app`
当前 `master`：`8373d45c`
版本：`versionCode 1025` / `versionName 0.119.0-beta.3-a11.2`
Release：https://github.com/Zhiyu722/termux-a11/releases/tag/v0.119.0-beta.3-a11.2%2B8373d45 （构建中）
状态：**`v0.119.0-beta.3-a11.1` 已装到用户真机、`/sdcard` 访问正常；`a11.2` 后台保活修复已推送，CI 构建中，待返测**

---

## 一、需求（来自 `/storage/emulated/0/MT2/apks/target.txt`）

1. 把仓库更新到「0.019」（= 用户在用的 `Termux_0.119.0-beta.3.apk`）的新功能，并**保留 A11 存储修复**。
2. 默认 apt 源改清华 TUNA（指 **Termux 内部**的 `$PREFIX/etc/apt/sources.list`，不是本机 Debian 的源）。
3. push 到 GitHub 并用 Action 编译。
4. 新增「保持屏幕常亮」功能。

---

## 二、关键事实与判断

### 1. 用户给的 APK 就是官方 v0.119.0-beta.3，不是魔改版
`aapt2 dump badging` → `versionCode='1022'`、`versionName='0.119.0-beta.3'`、AGP 4.2.2、compileSdk 30、minSdk 24。
和 `v0.119.0-beta.3` tag 源码的 `build.gradle`/manifest 完全对得上（初判「第三方魔改」是错的，已推翻）。

### 2. 仓库基线其实是官方 master，比 beta.3 更新
compare `v0.119.0-beta.3...master` → diverged，ahead 69 / behind 45。
beta.3 独有那 45 个提交里，绝大多数是 Release 提交和「退回旧行为」的兼容补丁（旧 `TERMUX_APP__*` 变量名、禁用 `TERMUX_APPS_DIR`/`TermuxAmSocketServer` 等）。
**真正可移植的功能只有 3 项**，已全部补上：

| 上游提交 | 内容 | 落在哪 |
|---|---|---|
| `8cdeb552` | Android 11+ 优先申请 `MANAGE_EXTERNAL_STORAGE` | `PermissionUtils.java` + `TermuxActivity.java` |
| `2cfbfcd7` | 默认扩展键改 `DRAWER`/`PASTE`/`SCROLL` | `TermuxPropertyConstants.java`（1 行） |
| `46cd5143` | bootstrap 变体 min/max SDK 校验 | `app/build.gradle` + `TermuxInstaller.java` + `strings.xml` |

所以**没有把仓库 rebase 到 beta.3**（那等于降级、丢掉 master 的 69 个修复），而是「版本号对齐 beta.3 语义 + 精准移植缺失功能」。

### 3. 最大的坑：存储权限移植写错了，`ls /sdcard` 仍然 Permission denied
第一版移植照抄上游：`checkLegacyStoragePermission = SDK_INT < 30`，且申请时 `prioritize = true`。后果：

- Android 11–13 上只检查 `Environment.isExternalStorageManager()`（「所有文件访问」AppOp）；
- 申请时又被 `prioritize=true` 直接踢到「所有文件访问」设置页；
- **`READ/WRITE_EXTERNAL_STORAGE` 运行时权限从未被申请过**，进程 UID 没有存储权限 → `ls /sdcard` → `cannot open directory '.': Permission denied`。

正确逻辑（第二版，也就是最终版）：

- 检查：`hasStorageAccessPermission()` —— 先看 `isExternalStorageManager()`；否则用 legacy 权限判断；
  Android 14+ 还要 `Environment.getExternalStorageDirectory().list()` 实测能否列目录（因为那边 legacy 只给媒体粒度权限）。
- 申请：`shouldPrioritizeManageExternalStoragePermission() = SDK_INT >= 34`。
  - Android 11–13 → 走 legacy 权限，普通授权弹框，点了就生效；
  - Android 14+ → 走「所有文件访问」。

教训：**上游的 `prioritize=true` 只适用于它自己的构建配置场景；本仓库 targetSdk=28 时直接照抄会导致 legacy 权限永不申请。** 移植涉及权限的代码必须对照 targetSdk 想清楚。

---

## 三、代码改动清单

| 文件 | 改动 |
|---|---|
| `app/build.gradle` | `versionCode 1024`、`versionName "0.119.0-beta.3-a11.1"`；新增 `bootstrapMinSdk/MinRelease/MaxSdk/MaxRelease`、`buildMinSdk/buildTargetSdk`；4 个 `buildConfigField`；`minSdk` 按变体（android-7 → 24，android-5 → 21） |
| `app/src/main/java/com/termux/app/TermuxActivity.java` | 首次启动自动申请存储权限；`hasStorageAccessPermission()`；`shouldPrioritizeManageExternalStoragePermission()`；`requestStoragePermission()` 传该判断；补 `import android.os.Build/Environment`、`java.io.File` |
| `app/src/main/java/com/termux/app/TermuxInstaller.java` | bootstrap 装完写 `$PREFIX/etc/apt/sources.list` 为清华 TUNA（`writeDefaultAptSourcesList()`）；新增 `checkIfMinOrMaxSdkVersionIsIncompatible()` 及其调用 |
| `termux-shared/.../PermissionUtils.java` | 新增 `prioritizeManageExternalStoragePermission` 参数（`checkAndRequestLegacyOrManageExternalStoragePermission`、`...IfPathOnPrimaryExternalStorage`）+ javadoc |
| `termux-shared/.../TermuxPropertyConstants.java` | 默认扩展键 → `[['ESC',{key:'DRAWER',popup:'PASTE'},'SCROLL','HOME','UP','END','PGUP'], [...]]` |
| `app/src/main/res/xml/termux_terminal_view_preferences.xml` | 新增 `keep_screen_on` 开关 |
| `app/.../settings/termux/TerminalViewPreferencesFragment.java` | `keep_screen_on` 的 get/set（映射到既有偏好 `screen_always_on`） |
| `app/.../terminal/TermuxTerminalViewClient.java` | `onResume()` 重新应用 `setKeepScreenOn()`，改完设置回终端立即生效 |
| `app/src/main/res/values/strings.xml` | keep-screen-on 三件套 + bootstrap 变体不兼容提示两条 |
| `.github/workflows/debug_build.yml` | release 标签 `TAG="v${VER}"`（原来多拼一次 `-a11`，产生过 `v0.119.0-beta.3-a11-a11`） |
| `README.md` / `CHANGELOG-a11.md` | 定制说明与变更记录 |

---

## 四、环境坑（下次省时间）

1. **直连 github.com 完全不通**：`curl https://github.com/...` 超时、`git clone/fetch/push` 报
   `GnuTLS recv error (-110)`。但 `api.github.com` 和 `gh-proxy.com` 可用。
   - 拉源码/下 APK：`https://gh-proxy.com/https://github.com/...`（tarball、release asset 都行）
   - 元数据：`gh api`
   - **push**：git 推不上去（gh-proxy 也不支持带认证的 push），改用 Git Data API 建 commit 再 PATCH ref。
     脚本已存 `/root/push_api.py`（自动读 `gh auth token`，按 `HEAD^..HEAD` 的改动建 blob → tree → commit → 更新 master）。
2. **本地不能编译**：没有 Android SDK（`ANDROID_HOME` 空）、没有 gradle/zipalign/apksigner，只能靠 GitHub Actions 验证。
3. **代理下大文件慢**：38MB 的 APK 走 gh-proxy 常有 280s 超时，超过就后台下。
4. `gh api --jq` 里不能写 `{status,ahead:ahead_by}` 这种（会当成函数调用），要写 `.status, .ahead_by`。

---

## 五、验证手段（可复用）

```bash
# 版本/权限
aapt2 dump badging app.apk | head -2
aapt2 dump permissions app.apk | grep -i "EXTERNAL\|MANAGE"

# 确认改的代码真的进了 dex
unzip -o -q app.apk -d x && for d in x/classes*.dex; do
  echo "$d tuna=$(strings $d | grep -c mirrors.tuna) keep=$(strings $d | grep -c keep_screen_on)"; done
```

实测结果：`versionCode='1024'`、`MANAGE_EXTERNAL_STORAGE` 在清单里、dex 中能搜到 `mirrors.tuna.tsinghua.edu.cn` 和 `keep_screen_on`。

---

## 六、遗留 / 下次可做

- release 里还留着历史 tag `v0.119.0-beta.3-a11`（对应 `+d11358f` 那个有 bug 的包），没删；需要可清理。
- master 里 `gradle.properties` 的 `minSdkVersion=21` 现在 app 模块不再直接用（app 用 `buildMinSdk`），其余模块仍引用，别乱删。
- 若要彻底对齐上游最新版，只需把 master 的 upstream 同步一遍，上述 4 项定制都在少数几个文件里，冲突面很小。

---

## 七、`v0.119.0-beta.3-a11.2`：后台保活修复（2026-11-03）

反馈：「Termux 挂在后台的时候，过一会，它会自动退出你正在跑的项目」。别的设备反馈，不是本机
（本机此前靠 `/root/termux-keepalive.sh` 缓解）。改动：

1. `TermuxService.onDestroy()`：删掉 `if (!mWantsToStop) killAllTermuxExecutionCommands()`。
   被系统停掉服务时不再 SIGKILL 所有会话 —— 这就是「项目自动退出」的直接代码路径；
   用户主动点通知栏 Exit 仍走 `actionStopService()` 正常清理（`mWantsToStop=true`），不会泄漏孤儿进程。
2. `TermuxService.onStartCommand()`：`START_NOT_STICKY` → `START_STICKY`，
   服务被系统杀掉后会被自动重建并重新进入前台（通知恢复），而不是静默死亡。
3. `TermuxActivity.onCreate()`：首次进 app 自动弹窗「Keep Termux alive in the background?」，
   **Allow** 按钮 → `ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`（系统忽略电池优化授权页），
   **Not now** 关闭。只弹一次：新偏好 `ignore_battery_optimizations_requested`
   （`TermuxPreferenceConstants.TERMUX_APP` + `TermuxAppSharedPreferences` 读写），
   已白名单时不弹。
4. 版本 `versionCode 1025` / `versionName 0.119.0-beta.3-a11.2`。

**返测路径**：等 CI（run 10）出包 → 装 `apt-android-7` 的 universal/对应架构包（覆盖安装，
versionCode 1025 > 1022）→ 首次启动应弹窗 → Allow → 后台跑一个长命令（如 `sleep 600; echo done`）
或 proot 容器 → 切后台、锁屏，过一阵回来确认进程还活着；弹窗选了 Not now 的机子，
在系统设置 → 电池/后台高耗电里手动放行 Termux 再测。

**仍要提示用户的点**：Android 12+ 的 phantom process killer 在 app 权限之外，若后台跑大量子进程
（proot 等）仍被杀，需 adb/root 侧执行
`settings put global settings_enable_monitor_phantom_procs false`（本机 keepalive 脚本就在做这个）。

## 八、`v0.119.0-beta.3-a11.3`：移除 app 内全部 stop 路径 + 自动持锁（2026-11-04）

测试机是 **Android 11**。a11.2 返测仍反馈「后台挂一会就 stop」。a11.2 只删了 `onDestroy()` 里的
`killAllTermuxExecutionCommands()`，但服务自己还有「没会话就停服务」的路径；服务一停，进程就从
`FOREGROUND_SERVICE` 掉回 cached，被系统的 cached-app freezer / phantom killer / 厂商省电策略
接管，会话里的项目就跟着停。本次把 app 内所有非用户触发的 stop 去掉：

1. `TermuxService.updateNotification()`：删掉「`mWakeLock == null && 无会话 && 无任务` →
   `requestStopService()`」分支，只保留 `notify()`。现在 **只有**用户点通知栏 Exit
   （`ACTION_STOP_SERVICE`，显式 `mWantsToStop=true` 并清理会话）才会停服务，前台服务覆盖 app
   整个生命周期。
2. `TermuxService` 新增 `syncKeepAliveWakeLock()`：有会话/任务时自动持
   `PARTIAL_WAKE_LOCK` + `WIFI_MODE_FULL_HIGH_PERF`，最后一个会话/任务退出时自动释放；
   在 `createTermuxSession` / `createTermuxTask` / `onTermuxSessionExited` / `onAppShellExited`
   的列表变更处调用。
3. `actionAcquireWakeLock()` 拆出 `acquireWakeLocks(boolean requestBatteryOptimizationWhitelist)`：
   自动持锁不弹系统电池优化对话框，手动点通知栏 Wakelock 仍弹。
4. 首个启动的保活弹窗文案补上 Android 11 / 国产 ROM 的「自启动 / 后台高耗电 / 最近任务锁定」指引。
5. 版本 `versionCode 1026` / `versionName 0.119.0-beta.3-a11.3`。

**为什么 Android 11 更容易被杀**：11 没有 Android 12 的 cached-app freezer 和 phantom
process killer，所以剩下的主要是厂商（vivo/OPPO/小米/华为）的「后台高耗电」「自启动」管理和
省电模式，这些不在 app 权限内 —— app 侧能做的只有：常驻前台服务 + 自动持锁 + 引导用户放行。
若测试机仍被杀，让用户在系统设置里放行 Termux 的「自启动」「后台高耗电/允许后台活动」，
并在最近任务里下拉锁定；这也解释为什么同版本在部分机器上正常、部分机器上死活保不住。

**返测（2026-11-04）**：反馈问题的 Android 11 机器安装 `v0.119.0-beta.3-a11.3` 后，后台不再被停，
用户确认修复。⇒ a11.2 的缺口就是 `updateNotification()` 里「无会话且无 wakelock → `requestStopService()`」
这条自停服务路径；`a11.3` 的「永不停服务 + 运行中自动持锁」有效。
