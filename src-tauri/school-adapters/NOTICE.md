# 拾光适配器本地资源

来源：https://github.com/ShiGuangSchedule/shiguang_warehouse

最初引入的上游 revision：`462690b3dd7698118841a89f8e524528e9a8b67c`，不表示本地资源仍与该版本逐字相同。最近成功更新的上游提交、归档地址、上游统计与本地清单以同目录 `provenance.json` 为准。

上游资源采用 [MIT](https://github.com/ShiGuangSchedule/shiguang_warehouse/blob/main/LICENSE)，Copyright (c) 2025 星河欲转；完整许可见同目录 `LICENSE`。资源脚本、根索引、学校 adapters.yaml 由本项目维护本地修改并在开发／构建阶段跟进上游；`catalog.json`、`provenance.json` 和原生 include_str 查找表为本项目生成产物。分发这些资源时须同时保留 MIT 许可、版权声明及来源信息。依约复用公开 MIT 资源无需另行申请代码使用许可；这不授予拾光商标／品牌使用权，也不包括私有服务、账号、凭据或接口授权。

## 开发／构建时更新

在项目根目录运行 `npm run update:school-adapters`（即 `python scripts/update-school-adapters.py`）可手动检查上游公开仓库 `main`；更新器先解析为不可变提交，再下载、校验并合并资源，不执行下载的 JavaScript。可用 `--revision <40位提交哈希>` 指定版本，或用 `--check` 下载并验证合并结果而不写入源资源。

`npm run build` 通过 `prebuild` 调用更新器的 `--automatic`，自动检查缓存最长 24 小时；手动更新不受此缓存限制。设置 `CAMPUS_ADAPTER_UPDATE=0` 可跳过自动检查以离线或可复现构建，不影响手动更新。预期的下载或资源校验失败会明确警告、保留旧资源并继续构建；Python／PyYAML 缺失及意外程序错误不会被静默忽略。检查缓存和锁保存在忽略提交的 `.cache/school-adapter-update/`，不属于交付资源。

更新以原始上游文件校验值为合并基准，保护本地修改、新增文件和有意删除；受保护路径会报告供开发者人工合并，不以当前本地校验值冒充原始上游基准。合并后的实际目录须通过离线生成器校验，资源目录与原生查找表整体应用，失败保留原内容；未引用的本地脚本和本地归属文档不自动清除。交付前须检查变更、验证并重新构建；已安装应用不在线热更新这些资源。

## 再生成

在项目根目录运行 `python scripts/vendor-school-adapters.py`。需要 Python 3.10+ 和已安装的 PyYAML（可预先通过 `python -m pip install PyYAML` 安装）。生成过程完全离线：读取本目录现有的根索引、各学校 adapters.yaml、JavaScript 和 LICENSE，不下载、不联网、不执行 JavaScript，也不覆盖这些本地源文件。仅重写 `catalog.json`、`provenance.json` 和原生查找表；保留未引用的本地脚本，不删除其他文件。现有 `provenance.json` 是原始来源信息的输入，须保留；上游统计无法由本地资源重建时沿用其中的历史数据，本地清单、统计与校验值则重新计算。

## 清单契约

`catalog.json`：`{revision:string,schools:[{id:string,name:string,initial:string,adapters:[{id:string,name:string,category:string,script:string,entryUrl:string,maintainer:string,description:string}]}]}`。

`script` 是相对于本目录的 `resources/...` 路径。适配项 id 保留上游值，生成时校验全局唯一。`src-tauri/src/school_adapter_resources.rs` 通过 `script(id)` 返回编译期内嵌的脚本文本，未知 id 返回 None。

排除 GLOBAL_TOOLS（包括其组件测试、代码测试和分享码工具），不按 GENERAL_TOOL 类别筛选，因此保留正方、超星、青果、URP 四个通用教务。保留 HBUE 根节点及其空 adapters 数组，不把 HBUE/school.js 擅自提升成可用适配项。

## 数量与研究口径

最初来源记录的 283 个根节点、302 个 JavaScript 文件属于历史统计，不代表最新上游或本地数量。最新成功更新的上游统计与当前有效本地统计分别记录在 `provenance.json`；`catalog.json` 表示实际可用适配项。空 HBUE 节点、未引用脚本和排除的 GLOBAL_TOOLS 会导致节点、脚本与适配项数量不同，不为对齐数量删除本地资源或带回通用工具。

## 复用边界

`entryUrl` 保留来源值，可能包含明文 HTTP 入口；`provenance.json.httpEntries` 按 schoolId/adapterId 列出当前入口，调用方也可检查 URL scheme。不得静默改成 HTTPS。HTTP 登录存在凭据传输风险，应由调用方明确提示并让用户选择；空入口由用户提供，不是可自动导航的地址。

这些是需在已登录教务页面执行的脚本，不是纯解析函数。它们可读取页面、进行同源请求和访问会话存储，并调用 `window.shiguangBridge` / `window.shiguangBridgePromise`。本地资源可复用不等于账号或真实站点已验证，也不表示应授予远程页面原生通用权限。宿主须实现受限桥接、预览和确认工作流；不得记录或回传密码、Cookie、token。作息与课程配置也需按宿主能力解析，不可静默伪造课程数据。

`provenance.json.sha256` 记录当前本地逐文件校验值（包括 catalog，不包含 provenance 本身及此归属文档），用于核对本地生成输入，不证明文件与原始上游一致；`upstreamSha256` 则记录更新所用原始上游文件的校验值，供后续合并使用，不能与本地校验值混用。根索引可能保留 GLOBAL_TOOLS 来源记录，但实际可用项仅以 catalog 为准，不打包 GLOBAL_TOOLS 资源。
