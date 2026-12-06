# campus-plan-helper · 学程

本地优先的学习计划应用，将课程表、任务、个人日程和节日放在同一个日历中。采用 Vue 3、TypeScript、Tauri 2 与 Rust / SQLite，包含 Windows 桌面端和 Android 原生工程。

日常记录保存在本机，不需要云账号。学习通读取和节日同步是可选的联网功能；目前不提供云端同步。

## 现有功能

### 日历、课程与任务

- **日历视图**：支持今日、本周、本月，按内容筛选，以及只显示开始／结束时间点。
- **课程表**：按教学周展示课程，保留真实上课时间、教师、地点和补充信息，支持课程编辑及停调补课。
- **任务**：支持待办、进行中、完成状态，可填写截止时间、开始时间或全天日期；没有日期的任务保留在未安排范围。任务列表中未完成任务按时间排序，已完成任务排在末尾，支持完成、恢复和删除。
- **重复任务**：按每 N 天、周或月重复，可设置截止日期；每次完成状态独立，不因完成一次而结束后续任务。
- **个人日程**：记录完整起止时间、地点、备注及开始前提醒，支持跨日；日程与需要完成的任务分开管理。
- **节日与纪念日**：手动保存名称和日期，不强制填写具体时刻。

### 课表导入

支持以下入口：

1. **学校／通用教务适配器**：选择适配项，在独立教务窗口由本人登录并打开完整课表，再手动读取。
2. **可见表格备用流程**：识别已打开页面的课程表，支持必要的手工映射与纠错。
3. **本机文件**：导入 HTML、CSV、XLSX 和兼容的课表分享 JSON。

所有入口均需核对第一教学周周一、教学周数、实际时间和课程预览，确认后才保存。缺少周次或真实作息时不会自动编造；重复导入保留来源关联，未出现在本轮结果中的旧课程不会自动删除。

学校适配资源源自[拾光适配仓库](https://github.com/ShiGuangSchedule/shiguang_warehouse)，由本项目维护本地修改，并在开发者构建时检查上游更新；已安装应用不在线热更新适配器。目录中存在学校或登录地址，不代表该学校已通过真实账号验证；部分上游入口仍为 HTTP，登录前请核对学校官方地址与连接安全性。

### 学习通只读来源

在设置中使用本人学习通账号连接，选择作业、考试和通知等读取范围后，点击「读取并加入」即可直接保存到本地，并显示实际新增、更新的任务数量；定期读取和后台运行需另行授权，定期读取默认每小时一次。

- 不签到、不答题、不提交，不进入考试作答页。
- 可从平台剩余时长推算预计截止，并明确标注“预计”；不会将缺少日期解释为已完成。
- 作业和考试没有可用日期时跳过新增；普通手动任务不受此规则影响。
- 登录信息由原生端处理，选择记住登录后使用本机安全存储，不通过记录包传递。
- 读取失败保留旧数据；平台接口变化、验证码、权限或账号状态可能导致读取不可用。

### 节日、提醒与 Android 小组件

- **节日同步**：显示常见公历／农历节日和公布的放假日，支持自定义 HTTPS JSON／ICS 来源、手动刷新与本机缓存；不包含全球所有节日。
- **本机提醒**：支持任务、日程提醒，系统通知和后台联网分别控制。Windows 提醒需要应用进程运行；Android 通知、精确提醒及后台执行受系统权限和省电策略限制。
- **Windows 托盘**：启用后台后可隐藏主窗口，通过托盘打开、暂停／继续后台或退出；支持可选的登录启动。
- **Android 桌面小组件**：提供“今日课程与日程”和“今日与本周任务”，支持手动刷新；不显示私人备注，也不依赖学习通后台联网。

### 本机数据与设备迁移

- 业务记录使用本机 SQLite 保存，支持工作区切换；Windows 可设置工作区根目录，重启后生效，旧目录不会自动删除。
- 设置中的“导出与导入”可生成完整记录包 `.cplbackup`，用于本人设备之间迁移。
- **记录包未加密、无需口令**，不包含学习通记录、账号密码、Cookie、来源绑定或设备登录会话。请仅交给可信设备，不要公开上传。
- **导入记录包会覆盖当前工作区的全部业务记录，不是合并**，文件中没有的旧记录也会移除。请先导出留存，核对预览后再确认。
- 首次使用提供分步引导，可退出并在设置中重新查看。

### 应用更新

- **Windows 安装版与 Android**：启动时检查官方稳定版本，也可在“设置 → 应用更新”手动检查或关闭启动检查；检查版本不会自动下载安装。更新说明按纯文本展示，下载有进度、失败可重试。
- **Windows**：沿用 Tauri 官方签名更新器，确认后下载、校验并启动原目录升级；安装会退出应用，请先保存未提交的编辑。独立 EXE 不冒充安装版，只提供官方发布页入口。
- **Android**：确认后下载兼容 APK，依次核对大小、SHA-256、更新签名、包名、版本与已安装应用签名，再交给系统确认安装。可取消下载；首次需本人允许“安装未知应用”，返回后继续安装，无需重新下载。打开系统安装界面不代表安装成功，不静默安装，也不使用 Windows 更新器。
- 网络、下载、签名或权限失败会明确报告，不当作“已是最新版本”。升级保留工作区、`data/`、身份及登录信息；不要卸载、清除数据或更换目录来绕过签名错误。旧版本没有完整更新入口，需要先手动覆盖安装一次带此功能的同签名版本。普通浏览器不提供原生更新。

## 开始使用

1. 启动原生应用，打开本机工作区。
2. 从“导入课表”导入课程，或直接在日历、任务页创建安排。
3. 在设置中按需连接学习通、配置节日同步和本机提醒。
4. 更换设备前，先通过“导出与导入”保存记录包；学习通需在新设备重新连接。

Windows 和 Android 的系统通知、小组件、后台自然周期及真实学校／学习通账号行为需要在对应设备上验证；源码实现、单元测试或编译成功不能保证每台设备与每个学校都可用。当前不将 macOS、Linux 或普通浏览器作为完整原生功能的支持承诺。

## 从源码运行

需要 Node.js / npm、Rust 和相应平台的 Tauri 2 构建依赖；适配资源更新与离线生成另需可用的 `python`（Python 3.10+）及预先安装的 PyYAML（`python -m pip install PyYAML`），构建不会自动安装 Python 依赖。Windows 需 MSVC C++ Build Tools、Windows SDK 和 WebView2；Android 另需 Java、Android SDK / NDK 及相应 Rust target。

```sh
npm ci
npm run tauri -- dev
```

Windows 请在已加载 MSVC 环境的终端中运行，避免误用 GNU 链接器。

常用命令：

```sh
npm run dev                         # 仅界面开发
npm run build                       # 前端类型检查与生产构建
npm run update:school-adapters       # 手动检查并安全合并上游适配资源
python scripts/vendor-school-adapters.py # 仅从本地资源离线再生成清单
npm run test:unit -- <测试文件路径>  # 定向前端测试
npm run tauri -- build --bundles nsis # Windows 安装包
```

普通浏览器没有原生 SQLite 工作区、学习通连接和系统能力，不能代替原生应用。Android 工程位于 `src-tauri/gen/android/`，不能将整个目录当作构建缓存删除。

`npm run build` 的 `prebuild` 会检查拾光公开仓库 `main`，固定到具体提交后下载并校验；自动检查缓存最长 24 小时，手动更新不受缓存限制。本地新增、修改与有意删除的资源受保护，冲突路径会报告供人工合并；更新通过有效合并资源的离线校验后才整体应用，再继续构建。具体来源提交、上游统计及本地校验值见 `src-tauri/school-adapters/provenance.json`。

预期的下载或资源校验失败会明确警告并保留原资源继续构建；Python／依赖缺失或意外程序错误不会被静默忽略。离线或可复现构建可在运行构建前设置环境变量 `CAMPUS_ADAPTER_UPDATE=0`（PowerShell：`$env:CAMPUS_ADAPTER_UPDATE='0'`；POSIX shell：`CAMPUS_ADAPTER_UPDATE=0 npm run build`），仅跳过自动检查，继续使用已提交的本地资源，不影响手动更新命令。更新只发生在开发／构建阶段，交付前仍需检查资源变更并完成验证与重建。

## Android 正式版（arm64）

使用现有 `src-tauri/gen/android/` 工程，不要重新初始化或删除工程。安装与该工程 Gradle 9.6／AGP 9.3 兼容的 JDK、Android SDK Platform 37、NDK，并设置 `JAVA_HOME`、`ANDROID_HOME`、`NDK_HOME`；Rust 需安装 `aarch64-linux-android` target。Java/Kotlin 源码的 JVM 11 编译目标不代表可用 JDK 11 运行 Gradle。

正式签名通过构建进程的环境变量提供（`.env` 不会自动加载）：

| 环境变量 | 内容 |
| --- | --- |
| `ANDROID_KEYSTORE_PATH` | 仓库外正式 keystore 的绝对路径 |
| `ANDROID_KEYSTORE_PASSWORD` | keystore 口令 |
| `ANDROID_KEY_ALIAS` | 正式签名私钥的别名 |
| `ANDROID_KEY_PASSWORD` | 对应私钥的口令 |

通过本机安全凭据管理或 CI secrets 注入这四个变量，不要将真实值写入源码、命令历史、日志或提交到仓库。缺少或空白的变量会使 release 构建明确失败；不会回退到 debug 签名，也不应发布未签名 APK。密钥文件损坏、口令或别名错误同样必须修正后再构建。

在已配置上述环境变量的终端、仓库根目录执行：

```sh
npm ci
rustup target add aarch64-linux-android
npm run tauri -- android build --apk --target aarch64
```

不要添加 `--debug`。正式 APK 位于 `src-tauri/gen/android/app/build/outputs/apk/` 下的 release 输出目录；具体 ABI／flavor 子目录及文件名以构建实际报告为准，不要误用 debug 目录或 `*-unsigned.apk`。发布前核对包名仍为 `org.personal.campusplanner`、版本、arm64 ABI、正式签名证书及不可调试标记，并在保留数据的设备上验证同签名覆盖升级。

正式 keystore、别名和两项口令必须长期离线安全备份；后续更新必须沿用同一签名身份。新正式密钥与已有 debug APK 的签名不兼容，系统会拒绝覆盖安装。**不要通过直接卸载、清除数据或换包名绕过**：先在旧应用中导出并核对 `.cplbackup`，记录工作区、身份和登录会话的保留／迁移安排；记录包不包含账号凭据、学习通来源绑定或设备会话，不能承诺用它完整恢复。未确认可保留必要数据与身份的迁移方案前，保留旧应用和数据。

## 发布 Windows 与 Android 更新

源码、开发、CI 构建和正式发布统一在主仓库 [hepeitui/campus-plan-helper-releases](https://github.com/hepeitui/campus-plan-helper-releases) 进行。

Windows 采用 [Tauri 官方签名更新器](https://v2.tauri.app/plugin/updater/)及 [Tauri GitHub Action](https://github.com/tauri-apps/tauri-action)，读取 `latest.json`；Android 读取 `android-latest.json`，按实际版本代码、最低系统版本和设备 ABI 选择签名 APK。只接受新版，不拉取源码或在设备上编译。客户端更新地址统一配置在 `src-tauri/tauri.conf.json`：`plugins.updater` 保存 Windows 端点及两端共用的更新公钥，`plugins.appUpdates` 保存发布页、Android 清单地址及下载主机白名单。更换为自己的 HTTPS 托管源时同时调整这些配置，并保留既有签名身份；不要在客户端加入私有仓库令牌。

首次发布前，在仓库 **Settings → Secrets and variables → Actions → New repository secret** 配置：

- `TAURI_SIGNING_PRIVATE_KEY`：与 `src-tauri/tauri.conf.json` 中公钥对应的私钥内容；不要填写本机路径，不要提交或公开私钥。
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`：私钥口令；无口令的密钥留空即可。

Android 发布另需 `ANDROID_KEYSTORE_BASE64`（正式 keystore 文件的 Base64 内容）、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS` 与 `ANDROID_KEY_PASSWORD` 四项 repository secrets；正式 APK 还使用上述 Tauri 更新私钥生成独立更新签名，工作流仅在构建期间恢复 keystore，并在结束时清理。工作流使用仓库自带的 `GITHUB_TOKEN` 和 `contents: write` 权限创建发布草稿，无需额外发行令牌或仓库变量；客户端更新地址必须与当前仓库一致。按照 AGPL 许可，发布同时附上对应版本的源码快照，不包含 Git 历史、本机记录或签名材料。客户端不携带 GitHub 令牌；网络不可达时会报告检查失败，而不是“已是最新版本”。

本机构建 NSIS 更新包也需设置 `TAURI_SIGNING_PRIVATE_KEY` 环境变量（可为私钥绝对路径或内容），有口令时同时设置 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`；`.env` 文件不会自动提供这两个构建变量。缺少私钥时不要关闭签名校验来绕过失败。

首次更新公钥必须与随首个安装包交付的私钥配对。请离线备份私钥；已有用户安装后，不要随意换公钥，否则旧应用无法验证新包。更新签名不等同于 Windows Authenticode，系统仍可能显示未知发布者提示。

每次正式发布：

1. 将 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 的版本同步提高，更新对应锁文件，使用稳定版本号。
2. 推送对应的 `vMAJOR.MINOR.PATCH` 标签；`.github/workflows/release.yml` 校验版本一致后构建签名 NSIS 安装包、签名与 `latest.json`，创建 **Release 草稿**，再构建正式签名的 Android arm64 APK、APK 更新签名与 `android-latest.json` 附到同一草稿。Android 清单由 `scripts/generate-android-update.py` 从实际 APK 元数据生成，不猜测版本代码或文件名。构建使用已提交的教务资源，不在发布时改写资源。
3. 下载草稿产物，在隔离安装目录、合成工作区及测试手机中验收覆盖升级，确认安装目录、数据库、身份与登录存储保留；核对两端更新清单及签名，填写更新说明后再发布正式 Release。草稿不会推送给已有用户。
4. 用旧的安装版本检查新版；真实下载安装、错误签名拒绝、取消下载、Android 权限设置返回与系统安装确认、Windows 重启和工作区保留均需隔离环境验收。不要以编译或界面测试通过替代真实升级验收。

工作流发布 Windows x64 NSIS 与 Android arm64 Release APK，不发布 Debug 包。Android 使用固定正式签名身份；安装设备必须满足最低系统版本和 ABI，并验证同签名覆盖安装。

尚无完整更新入口的旧版本，请先从[正式发布页](https://github.com/hepeitui/campus-plan-helper-releases/releases/latest)手动下载并同签名覆盖安装一次；不要卸载或清除数据。此后可在应用内检查更新。每个版本的对应源码同时提供为 `campus-plan-helper_<版本>_source.tar.gz` 附件。

## 技术与目录

| 目录 | 内容 |
| --- | --- |
| `client/app/` | 应用编排、首次引导与全局样式 |
| `client/features/` | 日历、任务、导入、来源刷新、文件迁移与设置 |
| `client/shared/` | 领域模型、工作区状态、原生桥接与共享组件 |
| `src-tauri/src/` | Rust 原生命令、SQLite、导入、文件迁移与后台逻辑 |
| `plugins/local-platform/` | Android 存储、提醒、小组件和系统交互 |
| `src-tauri/school-adapters/` | 本地教务适配资源及其许可、来源信息 |

## 许可与致谢

项目采用 [AGPL-3.0-or-later](LICENSE)。第三方资源按各自许可保留来源与版权声明：

- [拾光教务适配资源](src-tauri/school-adapters/NOTICE.md)：[MIT 许可](src-tauri/school-adapters/LICENSE)。
  上游[公开 MIT 许可](https://github.com/ShiGuangSchedule/shiguang_warehouse/blob/main/LICENSE)允许依约复用并保留版权及许可声明，无需另行申请代码使用许可；这不授予拾光商标／品牌使用权，也不代表获得其私有服务、账号、凭据或接口授权。
- [学校登录入口目录许可](client/features/import/school-login-catalog.LICENSE.txt)。
- 学习通接口实现参考 [xuexitong-cli](https://github.com/DanMo661/xuexitong-cli) 与 [chaoxing-list](https://github.com/Cooanyh/chaoxing-list)，保留 [xuexitong-cli MIT 声明](licenses/xuexitong-cli-MIT.txt)。
