# 拾光适配器本地资源

来源：https://github.com/ShiGuangSchedule/shiguang_warehouse

原始来源 revision：`462690b3dd7698118841a89f8e524528e9a8b67c`，用于标识引入时的上游版本，不表示本地资源仍与该版本逐字相同。

上游资源采用 MIT，Copyright (c) 2025 星河欲转；完整许可见同目录 `LICENSE`。资源脚本、根索引、学校 adapters.yaml 现由本项目在本地维护；`catalog.json`、`provenance.json` 和原生 include_str 查找表为本项目生成产物。分发这些资源时须同时保留 MIT 许可、版权声明及来源信息。

## 再生成

在项目根目录运行 `python scripts/vendor-school-adapters.py`。需要 Python 3.10+ 和已安装的 PyYAML（可预先通过 `python -m pip install PyYAML` 安装）。生成过程完全离线：读取本目录现有的根索引、各学校 adapters.yaml、JavaScript 和 LICENSE，不下载、不联网、不执行 JavaScript，也不覆盖这些本地源文件。仅重写 `catalog.json`、`provenance.json` 和原生查找表；保留未引用的本地脚本，不删除其他文件。现有 `provenance.json` 是原始来源信息的输入，须保留；上游统计无法由本地资源重建时沿用其中的历史数据，本地清单、统计与校验值则重新计算。

## 清单契约

`catalog.json`：`{revision:string,schools:[{id:string,name:string,initial:string,adapters:[{id:string,name:string,category:string,script:string,entryUrl:string,maintainer:string,description:string}]}]}`。

`script` 是相对于本目录的 `resources/...` 路径。适配项 id 保留上游值，此 revision 的 309 个 id 全局唯一。`src-tauri/src/school_adapter_resources.rs` 通过 `script(id)` 返回编译期内嵌的脚本文本，未知 id 返回 None。

排除 GLOBAL_TOOLS（包括其组件测试、代码测试和分享码工具），不按 GENERAL_TOOL 类别筛选，因此保留正方、超星、青果、URP 四个通用教务。保留 HBUE 根节点及其空 adapters 数组，不把 HBUE/school.js 擅自提升成可用适配项。

## 数量与研究口径

原始来源记录中，上游有 283 个根节点、302 个 JavaScript 文件；这些是历史来源统计，不代表本地修改后的上游现状。当前排除 GLOBAL_TOOLS 后，本地目录保留 282 个学校/通用教务节点，其中 281 个有适配项，另一个是 HBUE；共 309 个适配项、299 个 JavaScript 文件，其中 298 个被清单引用，HBUE/school.js 是未引用资源。所谓“281 根节点”是非空节点数；“302 脚本”是包含被排除 GLOBAL_TOOLS 三个脚本的原仓库总数。这里不为对齐研究口径删掉 HBUE 或带回通用工具。

## 复用边界

`entryUrl` 完整保留上游值，包含 78 个明文 HTTP 入口；`provenance.json.httpEntries` 按 schoolId/adapterId 列出全部入口，调用方也可检查 URL scheme。不得静默改成 HTTPS。HTTP 登录存在凭据传输风险，应由调用方明确提示并让用户选择；空入口由用户提供，不是可自动导航的地址。

这些是需在已登录教务页面执行的脚本，不是纯解析函数。它们可读取页面、进行同源请求和访问会话存储，并调用 `window.shiguangBridge` / `window.shiguangBridgePromise`。本地资源可复用不等于账号或真实站点已验证，也不表示应授予远程页面原生通用权限。宿主须实现受限桥接、预览和确认工作流；不得记录或回传密码、Cookie、token。作息与课程配置也需按宿主能力解析，不可静默伪造课程数据。

`provenance.json.sha256` 记录当前本地逐文件校验值（包括 catalog，不包含 provenance 本身及此归属文档），用于核对本地生成输入，不证明文件与原始上游一致；`resourcePolicy` 标识本地维护。根索引保留 GLOBAL_TOOLS 来源记录，但实际可用项仅以 catalog 为准，未打包 GLOBAL_TOOLS 资源。
