# 商业化交付、应用平台与 Provider 分阶段扩展

Status: active
Owner: sdkwork-vm
Application: sdkwork-vm
Updated: 2026-11-28
Specs: REQUIREMENTS_SPEC.md, APPLICATION_SPEC.md, INTEGRATION_SPEC.md, API_SPEC.md, DATABASE_SPEC.md, SECURITY_SPEC.md, PERFORMANCE_SPEC.md, OBSERVABILITY_SPEC.md, TEST_SPEC.md, QUALITY_GATE_SPEC.md, RELEASE_SPEC.md
Requirement: [REQ-2026-0002](../requirements/REQ-2026-0002-commercial-cloud-provider-readiness.md)
Architecture decision: [ADR-20261128-deployment-compute-vm-ownership.md](../../architecture/decisions/ADR-20261128-deployment-compute-vm-ownership.md)

## 1. Scope

本文档扩展[产品 PRD 基线](PRD.md)，定义异构 App 目标、Compute 集成、高可用与性能、对外标准互操作、云 Provider 商业支持矩阵和交付验收。附件中的 PRD 正文保持为基线，不把规划能力表述成已实现能力。

`P0–P3` 沿用产品 PRD 的阶段定义。表中阶段代表目标和完成顺序。Provider、App 目标或能力只有在该阶段退出证据通过并进入发布版支持矩阵后才受支持。

## 2. 权属与记录语义

| 信息或能力 | 权威系统 | SDKWORK VM 责任 | 商业交付检查 |
| --- | --- | --- | --- |
| App 身份、多平台目标、源代码、构建、不可变包、发布版本、渠道、应用部署意图及 rollout 状态 | `sdkwork-deployments` | 消费授权的目标和不可变包摘要；执行调用方授权的 Guest 工作负载 | rollout 记录和各目标的最终发布状态只由 Deployments 提供 |
| Compute 资源池、配额、节点、调度、Compute Instance、Allocation、生命周期期望状态及持久任务 | `sdkwork-compute` | 提供 Runtime Provider 与 Node/Guest 执行接口、真实能力和观测结果 | 调度及资源记录来自已认证的 Compute 公共服务契约 |
| Provider 特有执行、运行时能力、Node/Guest 操作、Provider 状态观测和有明确所有权的执行步骤证据 | `sdkwork-vm` | 提供版本化适配器，返回可关联 Compute task ID 与 Deployments release digest 的结果 | 不产生第二套应用发布、Compute 实例、Allocation 或持久任务主记录 |
| 商品 SKU、租户资源额度、计量汇总、订购与财务结算 | Compute 与既有有权财务/订单系统 | 返回来源可追溯的资源使用量、Provider 计量观察值和技术故障事实 | Provider 报价、成本估算和本地日志不能取代正式账本或对租户的最终账单 |

“应用 Deployment/rollout”表示 Deployments 权威记录的产品发布过程。“Guest Workload deployment”表示将已发布的应用包或标准工作负载安装到已授权 Compute Instance 的执行动作。SDKWORK VM 执行后者并返回逐步结果、日志/健康证据及外部 ID，不创建独立的 App Deployment、rollout 或 Compute Task 主记录。

跨系统调用必须使用已发布 API、RPC、事件或 SDK 契约，保留调用人、tenant、project、权限决策、幂等标识、request/trace ID 和外部资源标识。禁止跨仓库 SQL、复制主表或回传不明来源的默认租户。

基线 PRD 第 15 节列举的表名及第 19 节“PostgreSQL 保存租户、项目、实例、任务和部署元数据”描述首版产品必须具备的权威持久化能力，不表示所有表或记录由 VM 拥有。每项持久化验收由上述所属系统提供并由 SDKWORK VM 经授权的公开 API/SDK 集成验证。VM 只能保留有批准 owner、最少字段、保留期限的 Provider 配置引用、Compute/Deployments foreign references，以及 guest/runtime step results、审计相关引用和本地诊断证据；这些记录不能替代 Compute task/resource 或 Deployments rollout authority。

基线 PRD 中的 `Compute Lifecycle Engine`、`compute_instances` / `compute_nodes` / `tasks` 表名，以及工程目录示例中的 `sdkwork-vm-compute` 是产品流程和早期模块分解描述。按本扩展授权后，它们分别指由 Compute 调用的 Runtime Provider capability/command integration adapter、对 Compute-owned 主记录的逻辑引用和返回的执行 observation；不得据此声明 VM 拥有 Compute domain records、API 或调度。

## 3. 多形态 App 目标与 Runtime

Deployments 的 App 是包含一个或多个平台交付目标的产品身份。平台交付目标描述可构建、签名、分发或安装的 App artifact；Runtime 描述该 artifact 或工作负载运行的位置和契约。两者不能仅凭相同名称或文件类型推断兼容。

| Deployments 目标类型 | Compute Runtime 关系 | SDKWORK VM 支持边界 | 目标阶段与退出证据 |
| --- | --- | --- | --- |
| `linux_container`：发布带摘要/签名的 Linux OCI 工作负载 | Docker；后续可选 containerd | 运行容器并报告实际能力、健康和逐步结果；不自行发布 App rollout | P0：真实 Docker 生命周期和 Guest Workload 端到端测试；固定 OCI digest |
| `linux_virtual_machine`：Linux Guest 应用或服务包 | QEMU/KVM + libvirt | 对真实 Linux Guest 建立 SSH/SFTP 或 Linux Guest Agent 路径，执行兼容工作负载 | P0：真实 libvirt VM、真实 Guest、部署/健康/回滚用例 |
| `windows_virtual_machine`：Windows Guest 应用或服务包 | Hyper-V 或受支持的 VM Provider | 按明确的 Windows/Arch 与 WinRM/Agent 能力执行；不从 Linux 脚本行为推断支持 | P1：目标版本 Windows Guest 实测及 Access Provider 兼容测试 |
| `micro_vm` / `secure_container` / `sandbox` | Firecracker、Kata、gVisor 或已验收 Sandbox Provider | 只在 provider 宣告且真实安全边界测试覆盖的能力范围内执行 | P1/P3：隔离逃逸负测、资源限制、快照/恢复和故障证据 |
| `wasm_workload` | Wasmtime/Wasmer/WASI Runtime | 提供明确版本的 WASI 模块与 Host capability 适配；没有 Guest OS、SSH 或 VM 语义的假映射 | P3：规定的 WASI Profile、System Interface 与 Host Policy 契约测试 |
| Web PC/H5、Android、iOS、Harmony、Desktop、Pad、Mini Program 等终端 App artifact | 这些终端目标本身不属于 Compute Runtime | Deployments 负责终端构建、签名、渠道和 rollout。VM 只可提供另行声明并验收的 Linux 构建/test sandbox 或 Guest CI 环境 | P0：终端 artifact 身份、构建与 release 由 Deployments 验收；不宣称 VM 托管或安装了目标设备端 App |

该目标矩阵覆盖 PRD 中的 PC/H5/桌面/移动/迷你程序产品形态，同时将“交付到客户端”和“由虚拟计算环境执行”分开验收。未列入当前发布版白名单的目标必须由 capability response 标记 unsupported 并给出安全可公开的限制原因。

### 3.1 Provider 家族路线矩阵

此矩阵定义完整产品方向，不是当前支持清单。运行时抽象必须保留各平台的原生资源标识、状态机、网络/存储语义和操作限制。一个 Provider 的认证不能自动覆盖另一个 Provider，也不能从底层相同（例如 QEMU）推断上层管理 API、权限或恢复语义相同。

| Provider 家族 | 代表产品/接口 | 目标阶段 | 当前发布状态 | 商业支持最小证据 |
| --- | --- | --- | --- | --- |
| Linux VM / Hypervisor | QEMU/KVM、libvirt | P0 | libvirt Provider 和 SSH/SFTP 静态站点 Guest executor 已实现；Ubuntu 22.04 WSL 的真实 `qemu:///system` define/inspect/delete 测试已通过；未启动 Guest，Guest integration 与商业支持未验收 | Linux host 与已启动 Guest 的真实 create/inspect/start/stop/delete；Guest access、制品部署、health、rollback、恢复和升级兼容测试 |
| 容器 Runtime | Docker Engine | P0 | Docker Provider 已实现；Docker Engine 29.1.3 对 digest 固定 BusyBox 的真实 create/inspect/start/stop/restart/delete 测试已通过；默认测试为 opt-in，商业支持未验收 | 对声明的 Engine/API 版本运行真实生命周期、digest、并发/重试、隔离、健康和资源回收测试，并在发布 CI 中持续执行 |
| 容器 Runtime | containerd / CRI | P1 | 规划，未支持 | 真实 CRI/containerd 版本、snapshotter、镜像/权限、状态和失败恢复矩阵 |
| MicroVM | Firecracker | P1/P3 | 规划，未支持 | KVM 与 jailer 真实隔离、安全负测、启动/停止、快照限制、宿主故障和资源释放证据 |
| 安全容器 | Kata Containers、gVisor | P1/P3 | 规划，未支持 | 按确切 RuntimeClass/kernel/profile 测试 capability、安全边界、资源限制、日志和故障恢复 |
| 私有云 VM 平台 | Incus/LXD | P1/P2 | 规划，未支持 | 每个 API/daemon 版本的项目与权限隔离、image/storage/network、生命周期和升级兼容测试 |
| 编排平台 | Kubernetes | P1 | 规划，未支持；目标是受限 workload/runtime 集成，不是替代 Kubernetes | 明确 CRI/namespace/service-account/RBAC/network policy 和 controller reconcile 的真实集群测试 |
| 企业虚拟化 | VMware vSphere / ESXi | P2 | 规划，未支持 | vCenter/ESXi 与 API/SDK 版本、RBAC、datastore/network、VM lifecycle、Tools/Guest Operations、迁移和升级矩阵 |
| 企业虚拟化 | Microsoft Hyper-V | P1/P2 | 规划，未支持 | Windows host 与 Windows/Linux guest 版本、授权凭证、VHDX/VSwitch/checkpoint、integration services 和真实故障测试 |
| 私有云发行版 | Proxmox VE | P2 | 规划，未支持；不从 libvirt 适配自动推断 | 确切 Proxmox/QEMU API 与权限、cluster/storage/network、VM lifecycle、snapshot/restore 和节点失效验收 |
| IaaS 控制面 | OpenStack Nova | P2 | 规划，未支持 | Nova/Keystone 版本、region/project/flavor/image/Neutron/Cinder、异步任务与云盘/网络错误恢复测试 |
| 公有云 VM | AWS EC2、Alibaba Cloud ECS | P2 | 规划，未支持 | 由第 7 节分别对每个云、region/partition、API/SDK、架构和 resource profile 验收 |
| 公有云 VM | Azure Virtual Machines、Google Compute Engine | P2 | 规划，未支持 | 官方 API/SDK 版本、tenant/subscription/project、region/zone、IAM、image/network/storage 和费用来源测试 |
| 中国公有云 VM | Tencent Cloud CVM、Huawei Cloud ECS；按客户和合规区域评估其他云 | P2 | 规划，未支持 | 各云单独的账号/region/API/SDK/IAM、网络/磁盘、配额、异步状态、计量及真实故障恢复证据 |
| WASM Runtime | Wasmtime/Wasmer 与声明版本的 WASI profile | P3 | 规划，未支持；属于独立 workload runtime，不作为 VM 兼容声明 | 模块/系统接口 profile、host capability/security policy、资源预算、组件兼容与 sandbox escape negative tests |

发布矩阵按 `provider × product/API version × region/partition × host/guest OS × architecture × profile × capability` 逐项记录。某一格未验证时返回 unsupported，或在产品合同中明确限界；不能使用“支持 VMware/AWS/所有 VM”等不带版本和 profile 的笼统声明。平台优先级调整必须更新本矩阵、REQ 与路线图，并保留被推迟的目标及其未达退出证据。

## 4. Compute 调度、资源池与商业运营

调度算法、资源池和配额策略由 Compute 决定。VM 提供每个 Provider/Node 可验证的 runtime type/version、OS/CPU architecture、虚拟化能力、资源总量和可用性观察值。Compute 基于租户/project 权限、请求规格、配额、节点池余量、地域/可用区、架构、GPU、隔离等级和策略选择节点并创建 Allocation。VM 不实现第二个 Scheduler、资源目录或配额算法。

当前 Compute 合同已包含 tenant/project 级实例数、vCPU、内存和磁盘配额，并在容量分配事务内原子校验。Compute 另已发布只允许租户匹配 service principal 查阅 task 的授权 API、核验当前实例状态和原始 subject/project 的 Guest target 授权 API，并提供调用 VM runtime API 的 durable worker。Compute 已发布 `compute.workload.authorize` 的 federated IAM module manifest，但 IAM 目录物化、VM service-account role 和租户应用 `accessPermissions` 仍需部署配置。当前版本尚未建立独立 resource-pool 实体，因此没有 pool-specific quota 或池管理能力；不能把 node eligibility 过滤表述为完整资源池实现。VM pins Compute commit `99952f7665f5de504cef1f9396aade3422ec4c4b`，pool entity、pool membership、跨池调度策略及 pool quota 仍需后续 Compute 设计与验收。VM 的生产 task-authorizer HTTP client 已实现，artifact/Guest production resolver 与完整 App rollout 闭环仍待上游契约和验收。

Console/Operator API 必须在有权限的前提下展示来自 Compute 的池/节点/配额/Allocation/任务状态，以及来自 VM 的 Provider 连通性、能力、观察时间和健康信号；每个字段标明权威来源与最近成功同步时间。跨系统同步失败应保留原来源、年龄和错误，不能伪造刚刚刷新的成功状态。

商业运营面要求可审计地开通/吊销授权的 Provider 连接、托管并轮换 secret references、核对已启用的 Provider capability profile、查看任务成功率/延迟/重试率/故障队列及资源使用观察值、导出有访问审计的技术运营记录。租户身份/角色通过平台 IAM，资源 SKU/购买/额度通过 Compute 与既有权威域，账单、应收、发票和结算通过正式财务/订单域。VM 页面只能集成这些权威数据，不实现权限影子、售卖账本、可覆盖的虚构成本或硬编码配额。

用量数据必须能追溯 Provider 账户、区域、采样时间、计量单位、原始来源版本、外部资源 ID，及（适用时）汇率和价格表版本。报价或价目表变化只能生成有来源、采样时间的估值。没有签约价格、真实 usage billing API、币种和取整规则验证的 Provider 不得提供租户账单承诺。

## 5. 高可用与性能验收

Compute 是持久任务和调度的 owner；VM adapter/Node Agent 是可被恢复调用的执行边界。多副本执行使用 Compute 发放的带过期时间租约和 fencing generation。重复、迟到或租约失效的 runtime command 必须由幂等语义或 Provider Inspect/Reconcile 判断实际结果。没有持久任务权威方的 VM 进程不能把内存队列恢复成事实。

| 指标或故障情形 | 验收目标 | 证据 |
| --- | --- | --- |
| P0 service/API operation p95 | `<= 300 ms`，不计无法同步等待的 Provider 完整生命周期 | 代表性 production-like request profile、metrics/traces 和负载结果 |
| P1 bounded CRUD/list/search API p95 | `<= 500 ms` 产品目标，且不超过 SDKWORK `PERFORMANCE_SPEC.md` P1 `<= 800 ms` budget；明确性能等级 | 真实 PostgreSQL query plan、索引/tenant predicates，以及包含 auth 和序列化的负载结果 |
| 慢 Provider 生命周期操作 | 按 SDKWORK async command 契约接收，异步回报进度/结果；provider 等待不能拖住 HTTP 连接 | OpenAPI contract、真实 timeout/rate-limit/unknown-outcome 测试 |
| 元数据规模与状态同步 | PRD 的 `>= 10,000` Compute-owned metadata 记录与 `>= 1,000` 受管理实例状态同步目标 | Compute 权威 PostgreSQL/集成环境；测量耗时、陈旧度、错误重试、CPU/IO 资源 |
| API throughput | 按当前 SDKWORK `PERFORMANCE_SPEC.md` section 6.1 声明生产容量基线；默认每副本 steady-state `>= 50 req/s`、30 min sustained peak `>= 3x`，或记录获批的较低服务等级和容量边界 | 可复跑的 load-test 配置、结果和生产部署指标，不以代码计数估算 |
| 横向扩展与进程故障 | 两个以上进程/工作器并发执行任务，通过租约/栅栏/幂等保证正确的 side-effect 或可检测的结果未知；重启后 Compute 恢复且最终收敛 | 多副本并发、进程/节点失效、provider 超时后的真实 Inspect/Reconcile 测试 |
| PostgreSQL 故障与恢复 | 不降级为 server SQLite；练习 PostgreSQL 备份和恢复，记录任务状态、RPO/RTO 和 orphaned external resource 巡检 | 实际 PostgreSQL major version、备份 artifact、恢复日志、租户/唯一性和状态核验 |
| Provider 与 Agent 饱和 | 有界 worker pool、同步批次、timeout、退避、provider rate-limit、异常队列可观测 | 覆盖 Provider 429/5xx、agent heartbeat 断开与长尾延迟的压测和故障演练 |

所有 p95 和容量结果随发布版本、Provider 兼容版本、数据库版本和 deployment profile 记录。Mock 只用于本地单元和故障隔离语义测试，不构成 Provider 正常路径、隔离或 HA 商业验收证据。

## 6. 通用互操作标准

| 互操作边界 | 契约 authority | 可接受实现与验证 |
| --- | --- | --- |
| SDKWORK 控制/API 面 | SDKWORK `API_SPEC.md`、`WEB_FRAMEWORK_SPEC.md`、`WEB_BACKEND_SPEC.md`，OpenAPI 3.1.x | 使用 sdkwork-web-framework 标准 WebRequestContext；通过 `SdkWorkApiResponse`/RFC 9457 `ProblemDetail`、operation pattern、分页、async/idempotency/tenant negative tests 与 route collision checks 后才能发布 SDK |
| OCI image 与 workload artifact | Docker/Runtime 官方公开 API；OCI Distribution/Runtime 标准只适用于实现确实声称支持的子集 | manifest/digest、architecture/platform、签名/来源校验、不可变标识。可变 tag 不能单独满足发布证据；Docker 特有选项不得伪装成 OCI 通用选项 |
| VM/provider 管理 | Provider 官方公开的版本化 SDK、API 或过程协议 | 记录确切 runtime/provider product/version/API profile/region/cloud partition、凭证权限、状态模型、重试行为与停服策略 |
| Linux guest access | SSH RFC 协议族及加密传输、SFTP 实际实现的版本/扩展 | Key/host identity、用户授权、known-host policy、权限/传输/断线测试；仅端口可达不表示 Guest 可部署 |
| Guest Agent 与控制面 | 按版本演进的 Node/Guest Agent protocol；未来插件 IPC 使用明确版本的 gRPC/HTTP protocol | Unknown/unsupported message fail closed；协议矩阵、滚动升级兼容测试、mTLS/auth、签名发行物与重放/降级负测 |
| 跨系统实例和应用身份 | Compute、Deployments 公开 API/SDK/事件定义 | external ID 使用显式 provider/account scope；不得从相似字段、本地 SQL 或 ID 格式推断权限或资源同一性 |

具体协议版本必须在当前版本开发者规范和契约测试中写明。尚未固定正式版本和 mandatory profile 的功能仍处于 planned；不得据此宣称完整 OCI/OpenAPI 兼容或跨 Provider 语义等价。

## 7. AWS EC2 与 Alibaba Cloud ECS Provider 能力矩阵

矩阵涵盖 AWS EC2 和 Alibaba Cloud Elastic Compute Service (ECS)。两者虽都是云虚拟机 Provider，API version、identity、区域/zone、网络/磁盘策略、镜像权限、异步状态、限流、费用度量和资源释放语义分别测试。统一 API 必须保留供方限制，不等价时不能暴露成无差别成功语义。

统一验证依据：SDKWORK `INTEGRATION_SPEC.md`（公开 API、外部 ID、错误、超时、限流、secret、审计、provider contract tests）、`API_SPEC.md`（标准 async/错误）、`DATABASE_SPEC.md` 与 `SECURITY_SPEC.md`（租户隔离与授权）、`OBSERVABILITY_SPEC.md`、`PERFORMANCE_SPEC.md`、`SUPPLY_CHAIN_SECURITY_SPEC.md`、`TEST_SPEC.md` 和 `QUALITY_GATE_SPEC.md`。每个 Provider 的合同还必须引用该云当前官方操作/API version/region model/IAM 权限和官方 SDK 或 REST 签名规范。版本升级进入 review/compatibility 流程。本矩阵允许审计每个能力，不允许用 PRD 列出 Provider 名称代替支持声明。

初始官方 API 参考应在实现和每个支持版本 release review 时重新确认：[AWS EC2 `DescribeInstances` API reference](https://docs.aws.amazon.com/AWSEC2/latest/APIReference/API_DescribeInstances.html) 使用 EC2 API `2016-11-15` version；[Alibaba Cloud ECS `DescribeInstances` API reference](https://www.alibabacloud.com/help/en/ecs/developer-reference/api-ecs-2014-05-26-describeinstances) 使用 ECS API `2014-05-26` version。这些公开文档仅确定首个核验基线，不代表 VM 已实现 inventory 接口、权限 profile 或商业支持。每项变更的首发客户 region/partition、exact SDK release、IAM/RAM actions、签名机制和废弃窗口仍是 provider-specific ADR/contract evidence。

| 阶段 / 能力 | AWS EC2 | Alibaba Cloud ECS | 统一行为/失败语义 | 可验证退出证据 | 当前发布状态 |
| --- | --- | --- | --- | --- | --- |
| P2-A prerequisite：provider registration / capabilities / auth scope | 配置 AWS partition/region endpoint、account identity、最小权限 IAM role/credential reference 与轮换 | 配置 Alibaba Cloud region endpoint、account identity、RAM role/credential reference 与轮换 | 授权 secret store 保存凭证；租户、账户和外部资源 id 按 provider/account scope 隔离；health 不暴露 token | 真实测试账号完成凭证 create/rotate/revoke、least-privilege denied-operation、redaction audit | 规划；当前无商业支持 |
| P2-A read-only inventory：List/Describe | 按所选官方 EC2 API version 列出/读取区域、实例、实例规格、镜像/卷元数据 | 按所选官方 ECS API version 列出/读取地域、实例、实例规格、镜像/云盘元数据 | 只发现授权账号/region 可见资源；结果保留 provider native state、采样时间、分页与限流进度 | AWS 与 Alibaba 分别真实账号分页/限流/重试契约测试、外部 ID scope、租户越权、字段映射和敏感信息负测 | 规划；尚未交付云Provider |
| P2-B lifecycle：Start / Stop / Reboot / Delete | 每个 EC2 API operation 与 AWS 状态迁移、请求冲突和 termination/保护语义 | 每个 ECS API operation 与状态机、API 限流及 release/protection 语义 | capability 区分 graceful/force stop、reboot、termination/data loss、非幂等重试限制和 Inspect 需求；Delete 经 provider-specific retention/data-loss impact 审查、授权和明确操作确认 | 两边分别真实测试 prepared/active/stopped 转移、失败/迟到结果、权限拒绝、进程重启后 reconcile 正确 | 规划；尚未交付云Provider |
| P2-C create & resize：实例生命周期/规格 | EC2 规格、region/AZ/配额、AMI/launch metadata、实例状态和 resize 限制 | ECS 规格族、zone/库存配额、自定义镜像、启动设置和规格变更限制 | 缺容量/超配额/unsupported 架构或镜像应显示可判断错误；供方字段保存在版本化 provider profile | 每个 release target 执行 capability probe、quota denial、未知 create outcome recovery、resize failure/immutability、双账号隔离 | 规划；不得声称支持 |
| P2-C storage/network profiles | EC2 VPC/Subnet/Security Group、EBS 类型/可用区/加密与 profile 匹配 | ECS VPC/VSwitch/security-group、ESSD/云盘类型/zone/加密与 profile 匹配 | 明确 ingress policy、storage detach/data-loss/retention；不得用 `auto` 猜测安全默认值；敏感 config 不进日志 | 每个 profile 测试跨 zone 拒绝、加密、mount/detach、安全策略和资源回收。发布声明精确组合，不概括全部磁盘类型 | 规划；所有未验证子profile不支持 |
| P2-C snapshot / restore / backup | 分别定义 EBS disk、AMI 和 account/region copy 语义及支持参数 | 分别定义 ECS snapshot/自定义镜像与云盘恢复/复制语义 | 区分 disk-only/crash/application consistent；异步长操作任务化；实例快照不等于业务数据备份 | 真实快照、restore、跨区限制/加密授权、任务失败和数据一致性测试；固定 API version 和最终一致性/取消语义 | 规划；尚未交付云Provider |
| P2-D usage/cost observations | 官方 AWS billing/usage authority 或已授权来源，返回带来源/时间/币种/计量对象的 observation | 官方 Alibaba Cloud price/usage authority 返回带来源/时间/币种/计量对象的 observation | 价目表估值和实际计量分开；额度/合同/最终账务使用 Compute 与既有账务 owner 契约 | 权限/隐私审查，币种/区域/精度/退款/延迟对账case，陈旧数据 alarm 与ledger集成核验 | 规划；无计量证据则无对客账单承诺 |
| P2-D commercial operations | 区域 service health、API rate/concurrency、quota usage、retry/error queue、account credential rotation | 区域 service health、API rate/concurrency、quota usage、retry/error queue、account credential rotation | 支持 profile 按云/region/API/runtime version/image/network/architecture记录；供应方中断时展示 stale/degraded | 支持矩阵、真实整体验收、告警/轮换/恢复演练、升级兼容矩阵、签名/checksum/SBOM/provenance、手册和备份恢复证据 | 规划；商业release gate未满足 |

该表所列 P2 能力当前全部为“规划/未支持”。任一行只在相应 Provider 独立达成退出证据，并记载实际支持 profile/version 后才能列为 supported。Provider enumeration 或只读 discovery 不等于 create、guest access、snapshot、cloud billing、HA 或 commercial SLA。单云、单区域、单架构结果不能扩写成全Provider支持声明。

## 8. Provider 商业支持 Gate

发布版声明支持 Provider、Runtime 或 target 时，必须同时具有：

1. 固定发布版本的 provider/runtime/API/agent/profile version 与 OS/Arch/region/cloud endpoint matrix。
2. 逐操作 `capabilities`：支持级别、参数限制、前置条件、幂等性、超时重试、安全限制和 failure reason。
3. OpenAPI、route 和 release note 只引用生效实现，不用 fallback 构造成功结果。
4. 官方公开 API/SDK 来源与许可证明、provider permission map、rate limit、凭证轮换、生命周期错误表和升级兼容测试。
5. 声明的真实 provider 环境中，创建、Inspect、操作、失败/timeout recovery、权限拒绝、租户隔离和资源回收证据。Mock 和 simulator 单独标识。
6. 有界真实负载结果、task lease/fencing/多副本和 PostgreSQL 恢复 evidence，以及 immutable digest、checksum、签名、SBOM、provenance、升级/回滚和运维 runbook。
7. Provider outage/API 停服、下线、credential 执法、EOL、security patch 和客户影响的服务运维计划。

任一 required evidence 缺失时，对应 Provider/操作必须标为 planned、in-development、preview 或 unsupported；不得据此向客户承诺商业支持或 SLA。

## 9. 分期路线

| 波次 | 目标 | 先决条件 | 退出证据 |
| --- | --- | --- | --- |
| Foundation / P0 | 完成基线 PRD 首发闭环：Compute 和 Deployments 公共集成契约、真实 Docker/libvirt、Linux access/workload、Web/API/CLI、权限/审计/rollback | 正式 Compute、Deployments public contract 和获批数据/组件权属 | 基线 PRD 第 19 节逐项通过，在支持的 Linux/KVM、Docker、PostgreSQL 运行环境验收 |
| Scale / P1 | 多节点/资源池约束与跨节点 reconciliation、Windows Guest，以及 PRD列出的 Firecracker/containerd/Incus/Kubernetes 按优先级适配 | Compute scheduler API、runtime capability ABI 和 supported Guest OS contract 固定 | 真实跨节点压测、任务故障恢复、Guest compatibility、逐Provider能力和 PostgreSQL恢复证据 |
| Cloud foundations / P2-A | AWS EC2 和 Alibaba Cloud ECS read-only account/region capability 与 inventory | 官方 API/SDK version、least-privilege IAM/RAM policy、secret 管理、数据契约审查 | 独立真实账号、分页/rate-limit contract suites、越权/隔离/脱敏测试、可恢复 inventory reconcile |
| Cloud lifecycle / P2-B | AWS EC2 和 Alibaba Cloud ECS真实 lifecycle capability；分别评审删除等破坏性动作 | read-only 阶段退出、真实授权与幂等审批方案 | 每项 operation 逐Provider真实状态机、不可幂等限制、task fencing/retry/reconcile与审批审计证据 |
| Cloud provisioning / P2-C | AWS launch spec 和 Alibaba ECS 创建/规格变更的精确 image/storage/network profiles | lifecycle 行完成、测试区域/预算、已评审 launch profile contract | 每个 region/arch/profile create→access→workload→health→rollback闭环及资源清理 |
| Enterprise service / P2-D | 生产 HA 和性能、provider usage observation、运营与商业支持流程 | 至少一个 provider 的云端 P2-C profile验收 | metrics/load/DR/recovery、成本来源与财务授权契约、对外支持矩阵、release artifact与runbook |
| Advanced sandbox / P3 | AI Sandbox、WASM、Browser/Desktop、短期配额和高级发布 | 每个 sandbox隔离与数据保留契约审查 | 每provider isolation negative-test、artifact custody、自动回收、quota/billing/event和outage证据 |

上述阶段是规划要求，不表明任何 provider 或 capacity profile 已实现。路线变更须更新关联 REQ/ADR、验证证据和发布矩阵。

## 10. Specification Traceability

- Product outcomes and traceability: `REQUIREMENTS_SPEC.md`.
- Ownership and application architecture: `ARCHITECTURE_DECISION_SPEC.md`, `APPLICATION_SPEC.md`, `APPLICATION_LAYERED_ARCHITECTURE_SPEC.md`, `COMPOSABLE_ARCHITECTURE_SPEC.md`.
- Provider API and public SDK: `INTEGRATION_SPEC.md`, `API_SPEC.md`, `WEB_FRAMEWORK_SPEC.md`, `WEB_BACKEND_SPEC.md`, `SDK_SPEC.md`.
- Tenant/resource persistence: `DATABASE_SPEC.md`, `DATABASE_FRAMEWORK_SPEC.md`, `SECURITY_SPEC.md`, `SUBJECT_ID_SPEC.md`.
- Performance, reliability and operations: `PERFORMANCE_SPEC.md`, `OBSERVABILITY_SPEC.md`, `HEALTH_CHECK_SPEC.md`, `OPERATIONS_SPEC.md`.
- Provider/runtime and supply-chain release evidence: `TEST_SPEC.md`, `QUALITY_GATE_SPEC.md`, `RELEASE_SPEC.md`, `SUPPLY_CHAIN_SECURITY_SPEC.md`.

基线 PRD 第 14 节 `/api/v1` 样例路径是产品需求示例，并非当前 OpenAPI authority。实际 HTTP contracts 必须使用批准的 SDKWORK API surface、operation pattern、response envelope、认证/授权/tenant context、Web Framework request context、版本与分页规范。对外 release/API/SDK 命名须以经校验的 OpenAPI、route manifest 和已发布 consumer SDK 为准。
