# SDKWORK VM 产品需求文档（PRD）

**文档版本：** 1.0.0\
**项目名称：** `sdkwork-vm`\
**产品定位：** Universal Compute & Workload Management Platform\
**文档状态：** 产品基线 / 研发立项版\
**核心技术语言：** Rust\
**数据库：** PostgreSQL\
**客户端形态：** Web Console、CLI、API、Node Agent、Guest Agent

------------------------------------------------------------------------

## 1. 产品概述

### 1.1 产品背景

企业应用、AI
Agent、开发环境和自动化工作负载正在运行于越来越多样化的计算环境中，包括传统虚拟机、MicroVM、容器、安全容器、Sandbox、WASM
Runtime，以及 AWS、Azure、Google Cloud、阿里云、腾讯云等公有云实例。

不同基础设施拥有各自独立的管理接口、生命周期模型、访问方式、镜像格式和部署流程。用户通常需要分别使用虚拟化管理平台、容器平台、云厂商控制台、远程连接工具和自动化部署系统，导致资源管理碎片化、运维复杂、部署过程难以统一审计。

SDKWORK VM 的目标不是重新实现 QEMU、Docker、Firecracker 或
Kubernetes，而是在其上建立统一的资源抽象、生命周期管理、访问通道和工作负载交付体系。

### 1.2 产品定义

SDKWORK VM 是一个基于 Rust
构建的统一虚拟化与计算实例管理平台，面向单机、集群、私有云和公有云，统一管理不同类型的虚拟机、容器、Sandbox、WASM
实例和云计算实例，并提供标准化的实例内部内容部署能力。

平台由两个核心业务引擎组成：

1.  **Compute Lifecycle
    Engine（计算实例生命周期引擎）**：统一创建、导入、启动、停止、重启、暂停、恢复、快照、克隆、迁移、销毁等计算实例操作。
2.  **Workload Deployment
    Engine（工作负载部署引擎）**：统一向计算实例内部交付文件、应用、服务、脚本、运行环境、工作空间和
    AI Agent，并支持版本管理、健康检查、升级和回滚。

### 1.3 产品愿景

建立跨虚拟化技术、跨云平台、跨运行时的统一计算管理层，让用户能够以一致的方式创建计算环境、管理实例生命周期，并将业务内容安全、可追踪、可回滚地部署到任意受支持的计算环境中。

### 1.4 产品价值

-   **统一管理：** 通过统一实例模型管理异构计算资源。
-   **统一生命周期：** 将不同 Provider 的操作映射到标准生命周期接口。
-   **统一部署：** 将应用和工作负载部署从底层虚拟化技术中解耦。
-   **可扩展：** 通过 Provider
    插件适配新的虚拟化平台、云厂商和访问协议。
-   **可运营：** 提供多租户、配额、审计、监控、任务和成本统计基础。
-   **面向 AI：** 为 AI
    Agent、浏览器、开发工作空间和自动化任务提供可创建、可销毁、可恢复的隔离计算环境。

------------------------------------------------------------------------

## 2. 产品目标与范围

### 2.1 产品目标

1.  建立统一的 Compute Instance 资源模型。
2.  支持主流虚拟机、MicroVM、容器、Sandbox、WASM 和公有云实例。
3.  提供能力驱动的生命周期管理接口。
4.  支持实例创建、配置、启动、停止、重启、快照、恢复、克隆、迁移和销毁等操作。
5.  建立独立于 Runtime Provider 的 Instance Access Layer。
6.  建立统一 Workload、Deployment Package 和 Deployment 模型。
7.  支持文件、应用、脚本、服务、环境、工作空间和 Agent 部署。
8.  支持部署版本、健康检查、失败重试、升级和回滚。
9.  提供 Web Console、REST API、CLI 和可扩展 Provider 机制。
10. 从第一版开始具备多租户、项目隔离、权限控制、操作审计和安全凭证管理能力。

### 2.2 产品范围

  范围                                                       第一版要求
  ---------------------------------------------------------- ------------------------------
  计算实例统一模型                                           必须
  Provider 插件体系                                          必须
  QEMU/KVM + libvirt                                         P0
  Docker                                                     P0
  SSH/SFTP 访问                                              P0
  SDKWORK Guest Agent                                        P0
  Linux Guest                                                P0
  Windows Guest 基础访问与部署设计                           架构必须支持，实施按阶段交付
  文件与目录部署                                             P0
  脚本执行                                                   P0
  应用与服务部署                                             P0
  部署版本、健康检查、基础回滚                               P0
  PostgreSQL                                                 P0
  Web Console / API / CLI                                    P0
  多节点调度                                                 P1
  Firecracker、containerd、Kata、gVisor、Incus、Kubernetes   P1
  VMware、Hyper-V、Proxmox、OpenStack、公有云                P2
  高级 Sandbox、WASM、浏览器和桌面实例                       P3

### 2.3 非目标

-   不自研通用 Hypervisor，不替代 QEMU/KVM、Hyper-V、VMware 等底层技术。
-   不自研容器运行时，不替代 Docker、containerd、CRI-O、Podman。
-   不在第一版实现完整 Kubernetes 替代品。
-   不要求所有 Runtime 都支持完全相同的生命周期操作。
-   不把 SSH 作为所有实例唯一的访问方式。
-   不把部署回滚、实例快照恢复和业务数据恢复混为一谈。
-   不强制所有实例安装 SDKWORK Guest
    Agent；在技术可行且安全策略允许时，支持 SSH、WinRM、Guest
    Operations、容器 Exec 或 Sandbox API 等替代通道。

------------------------------------------------------------------------

## 3. 用户与使用场景

### 3.1 目标用户

-   云平台与基础设施管理员
-   企业 IT 与 DevOps 团队
-   软件研发团队
-   SaaS 平台运营团队
-   AI Agent 平台研发团队
-   私有化部署与交付团队
-   云服务和托管服务提供商

### 3.2 核心场景

**场景 A：统一管理异构实例**\
管理员在同一控制台查看来自 KVM、Docker、Kubernetes
和公有云的计算实例，并执行受支持的生命周期操作。

**场景 B：创建 VM 并部署业务应用**\
用户选择镜像、CPU、内存、磁盘和网络创建虚拟机，平台完成初始化、连接
Guest、上传制品、安装依赖、配置服务、启动应用和健康检查。

**场景 C：向已有实例部署内容**\
用户选择已有 VM、容器或 Sandbox，发布一个 Workload
版本，平台执行文件分发、配置更新、安装、启动和验证。

**场景 D：批量部署与升级**\
用户选择一组目标实例，设置并发数、失败阈值和升级策略，平台按批次执行并记录每个目标的部署结果。

**场景 E：为 AI Agent 创建隔离环境**\
平台按模板创建 VM、MicroVM 或 Sandbox，注入 Agent
工作目录、运行依赖和启动配置，运行结束后保存必要产物并按策略销毁实例。

**场景 F：实例故障恢复**\
管理员查看实例事件和任务记录，执行重启、快照恢复、重新部署或迁移等操作。

------------------------------------------------------------------------

## 4. 产品总体架构

### 4.1 架构分层

1.  **Management Plane**
    -   Web Console
    -   REST API
    -   CLI
    -   用户、租户、项目、权限、配额、审计
2.  **Control Plane**
    -   Instance API
    -   Lifecycle Controller
    -   Reconcile Controller
    -   Scheduler
    -   Task & Event Service
    -   Capability Registry
3.  **Compute Layer**
    -   Compute Instance Domain
    -   Image / Template
    -   Volume / Network
    -   Snapshot / Backup
    -   Console / Metrics
4.  **Runtime Provider Layer**
    -   QEMU/libvirt Provider
    -   Docker Provider
    -   containerd Provider
    -   Firecracker Provider
    -   Kubernetes Provider
    -   VMware / Hyper-V / Cloud Provider 等
5.  **Instance Access Layer**
    -   SSH / SFTP
    -   WinRM
    -   QEMU Guest Agent
    -   VMware Guest Operations
    -   Docker / containerd / Kubernetes Exec
    -   Sandbox API
    -   SDKWORK Guest Agent
6.  **Workload Deployment Layer**
    -   Workload Registry
    -   Deployment Package
    -   Artifact Manager
    -   Deployment Planner
    -   Deployment Executor
    -   Health Check
    -   Revision / Rollback
7.  **Node & Guest Agent Layer**
    -   Node Agent：管理受控主机上的 Runtime、资源和本地 Provider。
    -   Guest Agent：在 Guest OS 或受控实例内部执行受授权的操作。
8.  **Infrastructure Layer**
    -   Hypervisor、Container Runtime、Sandbox Runtime、WASM Runtime
    -   PostgreSQL、NATS、Redis、S3/MinIO
    -   Prometheus、OpenTelemetry

### 4.2 核心架构原则

-   Runtime Provider 与 Deployment Provider 解耦。
-   用户看到统一实例模型，底层保留 Provider 专有配置。
-   能力声明驱动 UI、API 和调度决策。
-   所有耗时操作以异步任务执行。
-   desired state 与 observed state 分离，通过 Reconcile 保持一致。
-   所有跨租户资源访问必须经过授权检查。
-   所有敏感操作必须可审计。
-   Provider 失败不能导致控制面数据库状态被错误地标记为成功。
-   不支持的能力必须明确返回，不允许静默模拟出不可靠的成功结果。

------------------------------------------------------------------------

## 5. 统一资源与领域模型

### 5.1 资源层级

``` text
Organization / Tenant
└── Project
    ├── Cluster
    │   ├── Node
    │   │   └── Runtime Engine
    │   │       └── Compute Instance
    │   └── Resource Pool
    ├── External Provider
    │   └── Provider-managed Compute Instance
    ├── Workload
    ├── Deployment
    ├── Image / Template
    ├── Volume / Network
    └── Snapshot / Backup
```

外部 Provider 资源不一定拥有 SDKWORK 管理的 Node。Node 与 External
Provider 必须是独立实体。

### 5.2 Compute Instance

Compute Instance 是平台统一管理的核心资源。

核心字段：

  字段                      说明
  ------------------------- ----------------------------------------------
  id                        平台唯一 ID
  tenant_id                 所属租户
  project_id                所属项目
  name                      实例名称
  description               描述
  instance_type             面向用户的实例类型
  runtime_ref               Provider、Runtime Engine、版本和外部资源标识
  placement                 Cluster、Node、Region、Zone
  resources                 vCPU、内存、磁盘、GPU 等资源规格
  image                     镜像及架构信息
  network                   网络模式、网卡、端口和出站策略
  storage                   Root Volume 和附加卷
  desired_state             用户期望状态
  observed_state            Provider 实际观测状态
  health                    健康状态
  generation                规格版本代数
  metadata                  用户元数据
  provider_spec             Provider 专有扩展配置
  created_at / updated_at   创建和更新时间

### 5.3 Instance Type 与 Runtime Type

两者必须分离。

**instance_type（产品语义）：** - `virtual_machine` - `micro_vm` -
`system_container` - `container` - `secure_container` - `sandbox` -
`wasm` - `cloud_instance` - `desktop_instance` - `browser_instance`

**runtime_type（底层实现）：** - `qemu` - `libvirt` - `docker` -
`containerd` - `firecracker` - `cloud_hypervisor` - `kata` - `gvisor` -
`incus` - `wasmtime` - `wasmer` - `kubernetes` - `aws_ec2` -
`azure_vm` - `gcp_compute` - 其他 Provider 标识

一个 `sandbox` 可以由 Firecracker、Kata、Docker 或第三方 Sandbox
Provider 实现。一个 `application` Workload 也可以部署到 VM、容器或
Sandbox。

### 5.4 状态模型

统一状态建议：

-   `pending`
-   `creating`
-   `provisioning`
-   `starting`
-   `running`
-   `stopping`
-   `stopped`
-   `restarting`
-   `pausing`
-   `paused`
-   `resuming`
-   `suspending`
-   `suspended`
-   `migrating`
-   `deleting`
-   `deleted`
-   `failed`
-   `unknown`

状态之外必须提供： - `desired_state` - `observed_state` -
`health_status` - `last_transition_at` - `last_error` - `generation` -
`provider_status`

不同 Provider 的原生状态必须保存在 Provider
状态扩展字段中，不能丢失底层信息。

### 5.5 能力模型

能力不能只使用布尔值。每项能力应包含： - 是否支持 - 能力版本 -
能力级别 - 参数限制 - 适用条件 - 运行时要求 - 失败原因或限制说明

核心能力： - create / import / clone / fork - start / stop / restart -
pause / resume - suspend / wake - reset - resize_cpu / resize_memory /
resize_disk - reconfigure - snapshot_disk / snapshot_memory -
restore_snapshot - checkpoint / rollback - live_migration /
cold_migration - console - exec - file_transfer - metrics -
network_policy - gpu_passthrough - guest_agent - workload_deploy

例如 Snapshot 必须区分 Disk-only、Memory+Disk、Crash-consistent 和
Application-consistent，不能将不同语义统一成一个无差别的
`snapshot=true`。

------------------------------------------------------------------------

## 6. 计算实例生命周期管理需求

### 6.1 生命周期操作清单

  操作               需求说明                      优先级
  ------------------ ----------------------------- --------
  Create             按规格创建实例                P0
  Import             导入已有实例或外部资源        P1
  Clone              克隆实例或模板                P1
  Fork               基于快照/检查点创建分支实例   P3
  Provision          初始化实例和系统环境          P0
  Start              启动实例                      P0
  Stop               停止实例                      P0
  Restart            重启实例                      P0
  Pause / Resume     暂停和恢复执行                P1
  Suspend / Wake     挂起和唤醒                    P1
  Reset              强制或软重置                  P1
  Resize             调整 CPU、内存、磁盘等        P1
  Reconfigure        修改实例配置                  P1
  Snapshot           创建快照                      P1
  Restore            从快照恢复                    P1
  Checkpoint         保存运行检查点                P2/P3
  Rollback           回滚到检查点或快照            P2/P3
  Migrate            冷迁移或热迁移                P2
  Evacuate           节点故障疏散                  P2
  Inspect            获取实例详情                  P0
  Metrics            获取资源指标                  P0
  Console            控制台连接                    P1
  Backup / Recover   备份和恢复                    P2
  Delete             删除实例                      P0
  Purge              清理实例及关联资源            P1

Provider 只需实现其真实支持的能力。平台应在调用前完成能力检查，并在 UI
中明确展示不支持、受限或需要额外条件的操作。

### 6.2 生命周期任务

每个生命周期操作必须创建任务记录，至少包含：

-   task_id
-   tenant_id / project_id
-   resource_type / resource_id
-   operation
-   idempotency_key
-   request_spec
-   task_state
-   progress
-   current_step
-   retry_count
-   timeout
-   cancelability
-   started_at / finished_at
-   error_code / error_message
-   provider_operation_id
-   audit_context

任务状态：
`queued`、`scheduled`、`running`、`waiting`、`succeeded`、`failed`、`cancel_requested`、`cancelled`、`timed_out`。

### 6.3 幂等与并发控制

-   创建、删除、启动、停止等操作支持幂等键。
-   同一实例不允许互相冲突的生命周期任务并发执行。
-   允许安全的只读 Inspect 与 Metrics 操作并发。
-   任务执行前检查实例 generation 和当前状态。
-   对 Provider 超时采用"结果未知"处理，先
    Inspect/对账，不能直接重复创建。
-   任务重试必须区分可重试错误和不可重试错误。

### 6.4 Reconcile 机制

控制器持续比较 `desired_state` 与 `observed_state`： 1.
获取实例当前规格与期望状态。 2. 从 Provider 查询真实状态。 3.
判断是否存在差异。 4. 生成可执行的调和动作。 5. 执行并记录任务。 6.
更新观测状态和事件。 7. 失败时退避重试并保留错误上下文。

不得在没有明确策略的情况下无限重试破坏性操作。

------------------------------------------------------------------------

## 7. Runtime Provider 需求

### 7.1 Provider 适配范围

**传统虚拟机与管理平台** - QEMU/KVM - libvirt - Proxmox VE - VMware
vSphere / vCenter - Microsoft Hyper-V - Xen / XCP-ng - bhyve -
VirtualBox - Apple Virtualization.framework（适用平台范围内）

**MicroVM** - Firecracker - Cloud Hypervisor - Dragonball - libkrun -
Unikraft

**容器与系统容器** - Docker - containerd - CRI-O - Podman - runc /
crun - LXC / Incus

**安全容器与 Sandbox** - Kata Containers - gVisor - OpenSandbox - E2B
类托管 Sandbox - Daytona 类开发环境 - 其他支持 API 的 Sandbox Provider

**WASM** - Wasmtime - Wasmer - WasmEdge - WAMR - Spin / wasmCloud
等上层运行平台

**云 Provider 与管理平台** - OpenStack - CloudStack - OpenNebula -
Harvester - Kubernetes - AWS EC2 - Microsoft Azure VM - Google Compute
Engine - 阿里云 ECS - 腾讯云 CVM - 华为云 ECS

该清单是产品适配目标，不代表第一版全部交付。具体支持程度必须以 Provider
能力声明和版本兼容矩阵为准。

### 7.2 Provider 设计要求

-   Provider 与核心领域模型解耦。
-   Provider 必须实现健康检查、能力发现和版本识别。
-   Provider 错误转换为平台统一错误码，同时保留原始错误。
-   Provider 操作必须支持超时和取消语义（若底层支持）。
-   Provider 必须声明资源 ID 映射方式。
-   Provider 必须支持周期性 Inspect 和状态同步。
-   Provider 配置必须支持凭证引用，不得明文存储密钥。
-   Provider 必须有兼容性测试和契约测试。

### 7.3 Provider 插件机制

推荐分阶段实现： - 第一阶段：Rust 内部 Trait + 编译期集成。 -
第二阶段：独立 Provider 进程，通过版本化 gRPC/HTTP JSON 协议通信。 -
后续：插件仓库、签名、版本分发、权限声明和运行隔离。

不建议早期依赖不稳定的动态 Rust
ABI。外部插件协议应定义版本兼容、认证、超时、错误模型和能力声明。

------------------------------------------------------------------------

## 8. Instance Access Layer 需求

### 8.1 设计目标

Runtime Provider 负责实例外部生命周期；Instance Access Layer
负责在实例内部执行操作。两者必须独立。

例如： - libvirt 管理 VM 的创建和启停。 - SSH/SFTP 或 Guest Agent 负责
VM 内部文件和命令。 - Docker API 管理容器，Docker Exec/Archive
负责容器内部操作。 - Firecracker 管理 MicroVM，Guest Agent 或 SSH 负责
Guest 内部操作。

### 8.2 Access Provider

首批访问方式： - SSH - SFTP - WinRM - PowerShell Direct - QEMU Guest
Agent - VMware Guest Operations - Docker Exec / Archive - containerd /
CRI Exec - Kubernetes Exec / Volume - Sandbox SDK / API - SDKWORK Guest
Agent

### 8.3 目标环境访问矩阵

  -----------------------------------------------------------------------
  目标环境                            推荐访问通道
  ----------------------------------- -----------------------------------
  QEMU/KVM Linux                      SDKWORK Guest Agent、SSH/SFTP、QEMU
                                      Guest Agent

  QEMU/KVM Windows                    SDKWORK Guest Agent、WinRM、QEMU
                                      Guest Agent（能力有限）

  VMware Guest                        VMware Tools / Guest
                                      Operations、SSH、WinRM

  Hyper-V Guest                       PowerShell Direct、WinRM、Guest
                                      Agent

  Docker                              Docker Engine
                                      API、Exec、Archive、Volume

  containerd                          CRI/Task
                                      API、Exec、Snapshotter/Volume

  Firecracker                         Guest Agent、SSH；Firecracker Host
                                      API 不等于 Guest 文件访问

  Kata / gVisor                       OCI / CRI、Exec、Volume

  Incus                               Incus API、Exec、Guest Agent

  Kubernetes Pod                      Kubernetes API、Exec、Volume、Init
                                      Container

  Sandbox Provider                    Provider SDK、File API、Execution
                                      API

  WASM                                WASI Host API、Module/Asset、WASI
                                      Invocation
  -----------------------------------------------------------------------

### 8.4 Access Session

Access Session 必须记录： - session_id - instance_id - access_provider -
authenticated_identity - credential_ref - permissions - created_at /
expires_at - session_state - audit_id

凭证不得返回给前端明文展示。访问会话应具备短期有效期、最小权限和可撤销能力。

------------------------------------------------------------------------

## 9. SDKWORK Guest Agent 需求

### 9.1 产品定位

SDKWORK Guest Agent 是安装在 Linux/Windows Guest 或受控运行环境中的轻量
Rust Agent，为平台提供统一的实例内部操作协议。

### 9.2 核心功能

-   Agent 注册与身份认证
-   心跳和在线状态
-   OS、架构、内核、主机名发现
-   CPU、内存、磁盘和网络信息采集
-   文件上传、下载、目录同步
-   命令执行与执行结果回传
-   环境变量和配置管理
-   软件包安装与卸载
-   服务启动、停止、重启和状态检查
-   日志采集
-   健康检查
-   Agent 自身升级和回滚
-   任务取消和超时处理

### 9.3 安全要求

-   双向 TLS 或等效强身份认证。
-   Agent 使用设备身份，不共享静态全局密钥。
-   凭证短期化、可轮换、可撤销。
-   命令执行采用授权策略和允许列表/策略引擎。
-   对高风险操作要求额外权限。
-   所有执行动作记录审计日志。
-   文件传输校验 Hash。
-   支持请求签名、防重放和速率限制。
-   Agent 升级包必须校验签名。
-   租户之间不得共享访问令牌和会话上下文。

### 9.4 Agent 不可用时的降级

Guest Agent 不在线时，平台可按目标类型尝试 SSH、WinRM、容器 Exec 或
Provider 原生接口。降级必须遵循访问策略，不得绕过用户配置的安全限制。

------------------------------------------------------------------------

## 10. Workload Deployment Engine 需求

### 10.1 产品定义

Workload Deployment Engine
是面向计算实例内部内容交付的统一部署系统。它不只是文件上传功能，而是管理制品、配置、依赖、安装、启动、健康检查、版本和回滚的完整执行系统。

### 10.2 Workload 类型

-   `files`：文件、目录、静态资源和证书。
-   `application`：二进制程序、DEB、RPM、MSI、桌面应用等。
-   `container`：OCI 镜像、容器应用和 Compose 类工作负载。
-   `service`：systemd 服务、Windows Service 等。
-   `script`：Shell、PowerShell、Python、Node.js 等脚本任务。
-   `environment`：用户、权限、环境变量、依赖和系统配置。
-   `workspace`：项目工作目录、开发环境和代码工作空间。
-   `agent`：AI Agent 运行包、配置和启动定义。
-   `browser`：浏览器运行环境、扩展、配置和启动参数。
-   `custom`：由扩展 Provider 定义的自定义类型。

### 10.3 核心能力

1.  Workload 创建、编辑、版本发布和归档。
2.  Deployment Package 上传、校验、存储和分发。
3.  目标实例选择与兼容性检查。
4.  Guest 环境发现和依赖检查。
5.  制品上传、解压、校验和权限设置。
6.  配置渲染和敏感参数注入。
7.  依赖安装和安装脚本执行。
8.  应用安装、服务注册和启动。
9.  健康检查与部署结果判定。
10. 部署日志、执行步骤和审计记录。
11. 失败重试、停止、回滚和重新部署。
12. 多实例并发部署和批次控制。

### 10.4 Workload 与 Runtime 解耦

Workload 描述"要部署什么"，Runtime 描述"运行在哪里"。一个 Workload
可以发布到多个不同 Runtime；一个实例也可以部署多个 Workload。

### 10.5 Deployment Package

建议标准目录：

``` text
my-service/
├── manifest.yaml
├── artifacts/
│   ├── linux-amd64/
│   ├── linux-arm64/
│   └── windows-amd64/
├── configs/
│   ├── default.yaml
│   └── production.yaml
├── scripts/
│   ├── install.sh
│   ├── install.ps1
│   ├── start.sh
│   ├── stop.sh
│   └── health-check.sh
└── services/
    ├── systemd/
    └── windows/
```

Manifest 至少包含： - apiVersion - kind - metadata.name / version /
labels - spec.type - spec.compatibility.os / architecture - artifacts -
configuration - dependencies - lifecycle.install / configure / start /
stop / uninstall - healthCheck - rollbackPolicy - permissions

Manifest 示例：

``` yaml
apiVersion: vm.sdkwork.io/v1
kind: Workload
metadata:
  name: sample-api
  version: 1.0.0
spec:
  type: application
  compatibility:
    os: [linux]
    architecture: [amd64, arm64]
  artifacts:
    - name: application
      source: artifacts/${OS}-${ARCH}/sample-api
      destination: /opt/sample-api/sample-api
      mode: "0755"
  lifecycle:
    install:
      - exec: "install -d /opt/sample-api"
    start:
      - exec: "/opt/sample-api/sample-api"
  healthCheck:
    type: http
    endpoint: "http://127.0.0.1:8080/health"
    intervalSeconds: 10
    timeoutSeconds: 3
    retries: 6
```

脚本和命令必须根据 Guest OS、架构和执行 Provider 选择，不能把 Linux
Shell 直接发送到 Windows 执行。

### 10.6 Deployment 生命周期

``` text
Pending
  → Validating
  → Preparing
  → Transferring
  → Installing
  → Configuring
  → Starting
  → HealthChecking
  → Succeeded
```

失败分支： - `Retrying` - `RollingBack` - `Failed` - `Cancelled` -
`PartiallySucceeded`

每个步骤必须独立记录状态、输入摘要、开始/结束时间、输出日志、错误码和重试次数。

### 10.7 部署策略

P0： - 单实例部署 - 指定版本部署 - 原地升级 - 健康检查 - 基础失败回滚 -
部署记录和日志

P1： - 批量部署 - 并发限制 - 分批部署 - 失败阈值 - 目标分组 -
部署计划预览

P2： - 滚动发布 - 蓝绿发布 - 金丝雀发布 - 自动暂停与人工确认 -
多区域发布

### 10.8 回滚语义

必须区分三种恢复：

1.  **Deployment Rollback**：恢复应用文件、配置和应用版本。
2.  **Instance Snapshot Restore**：恢复实例底层磁盘或内存状态。
3.  **Application Data Restore**：恢复数据库和持久化数据卷。

平台不得默认认为应用文件回滚可以恢复数据库数据。涉及数据迁移时，Workload
必须声明兼容性和迁移策略。

------------------------------------------------------------------------

## 11. 镜像、模板、存储与网络

### 11.1 镜像与模板

统一登记： - VM 镜像 - OCI 镜像 - MicroVM Kernel / RootFS - Sandbox
模板 - WASM Module - 实例模板 - Workload 基础镜像

记录镜像格式、OS、架构、版本、来源、校验值、兼容 Runtime
和安全扫描信息。

### 11.2 存储

支持： - Root Volume - Data Volume - Ephemeral Volume - Shared Volume -
Snapshot - Backup - Artifact Storage

P0 可先支持本地存储和常见块设备路径；后续扩展 Ceph、ZFS、NFS、S3/MinIO
等。对象存储主要用于镜像、制品、备份和归档，不应被错误地视为所有 Runtime
的可启动块设备。

### 11.3 网络

统一描述： - Network - Subnet - NIC - IP Address - Port Mapping -
Security Group / Firewall Policy - Egress Policy - DNS - Network
Attachment

不同 Provider 的网络实现保留扩展配置。统一 API
不得掩盖底层网络隔离能力差异。

------------------------------------------------------------------------

## 12. 多租户、权限与安全

### 12.1 多租户模型

-   Organization/Tenant 是租户边界。
-   Project 是租户内资源组织和授权边界。
-   一个租户可以拥有多个 Project。
-   Compute Instance、Workload、Deployment、Image、Volume、Network
    等资源必须带有租户归属。
-   数据库查询、对象存储路径、任务队列和 Agent 身份均需体现租户隔离。

### 12.2 角色与权限

初始角色： - Platform Admin - Tenant Owner - Tenant Admin - Project
Admin - Operator - Developer - Viewer - Auditor

权限维度： - 资源读取 - 资源创建/修改/删除 - 生命周期操作 - 快照与恢复 -
控制台访问 - Guest 命令执行 - Workload 发布 - Deployment 执行 -
凭证管理 - 审计查询

### 12.3 安全要求

-   所有 API 使用认证和授权。
-   Provider 凭证通过 Secret Manager 或加密凭证库管理。
-   敏感字段加密存储并限制读取。
-   API、Agent 和 Provider 通信使用 TLS。
-   操作审计不可由普通项目用户删除。
-   执行命令必须有权限边界和审计上下文。
-   文件制品应进行 Hash 校验，可配置恶意文件扫描。
-   对外暴露端口必须显式授权。
-   删除实例时明确关联 Volume、Snapshot、IP 等资源的保留策略。
-   防止跨租户 IDOR、路径穿越、命令注入和凭证泄漏。

------------------------------------------------------------------------

## 13. Web Console 信息架构

### 13.1 一级导航

1.  **总览**
    -   资源总量
    -   运行实例
    -   CPU / 内存 / 存储使用率
    -   Provider 健康状态
    -   最近任务与告警
2.  **计算资源**
    -   集群
    -   主机节点
    -   资源池
    -   GPU 资源
    -   外部 Provider
3.  **运行实例**
    -   全部实例
    -   虚拟机
    -   MicroVM
    -   容器
    -   系统容器
    -   安全容器
    -   Sandbox
    -   WASM
    -   云实例
    -   桌面实例
    -   浏览器实例
4.  **运行时与 Provider**
    -   Runtime Engines
    -   Provider 列表
    -   Provider 凭证
    -   能力矩阵
    -   连接状态
5.  **镜像与模板**
    -   镜像仓库
    -   实例模板
    -   Runtime 模板
    -   Sandbox 模板
6.  **存储与网络**
    -   Volume
    -   Snapshot
    -   Backup
    -   Network
    -   IP / Port
    -   安全策略
7.  **部署中心**
    -   Workloads
    -   Deployment Packages
    -   Deployments
    -   Revisions
    -   Rollbacks
    -   Deployment Targets
    -   部署日志
8.  **运维中心**
    -   任务
    -   事件
    -   监控
    -   日志
    -   告警
    -   审计
9.  **平台管理**
    -   租户
    -   项目
    -   用户与角色
    -   配额
    -   凭证
    -   系统设置

### 13.2 实例详情页

实例详情页至少包含： - 基本信息 - 运行状态与健康状态 - CPU / 内存 / 磁盘
/ 网络指标 - Runtime 与 Provider 信息 - 资源规格 - 网络与存储 -
生命周期操作 - Console / Exec（受权限控制） - Guest OS 与 Agent 状态 -
已部署 Workloads - 快照与备份 - 任务、事件、日志 - 审计记录

### 13.3 部署详情页

-   Workload 与版本
-   目标实例列表
-   部署总体状态
-   分步骤执行进度
-   实时与历史日志
-   健康检查结果
-   失败目标
-   重试与回滚操作
-   操作人和审计上下文

所有按钮必须依据实例状态、Provider
能力、用户权限和任务冲突状态动态启用或禁用。

------------------------------------------------------------------------

## 14. API 与 CLI 需求

### 14.1 API 设计原则

-   REST API 为基础管理接口。
-   统一分页、过滤、排序和错误响应。
-   异步操作返回 Task ID。
-   所有写操作支持幂等键。
-   OpenAPI 文档自动生成和版本管理。
-   API 版本采用 `/api/v1` 等明确路径。
-   长时间任务通过任务查询、事件流或 WebSocket/SSE 获取进度。

### 14.2 核心 API 示例

``` text
POST   /api/v1/instances
GET    /api/v1/instances
GET    /api/v1/instances/{id}
PATCH  /api/v1/instances/{id}
DELETE /api/v1/instances/{id}

POST   /api/v1/instances/{id}/start
POST   /api/v1/instances/{id}/stop
POST   /api/v1/instances/{id}/restart
POST   /api/v1/instances/{id}/snapshots
POST   /api/v1/instances/{id}/restore
GET    /api/v1/instances/{id}/capabilities
GET    /api/v1/instances/{id}/metrics

POST   /api/v1/workloads
GET    /api/v1/workloads
POST   /api/v1/workloads/{id}/versions
POST   /api/v1/deployments
GET    /api/v1/deployments/{id}
POST   /api/v1/deployments/{id}/retry
POST   /api/v1/deployments/{id}/rollback

GET    /api/v1/tasks/{id}
GET    /api/v1/providers
GET    /api/v1/runtimes
```

### 14.3 CLI 示例

``` bash
# 查看实例
sdkwork-vm instance list

# 创建实例
sdkwork-vm instance create -f instance.yaml

# 启动 / 停止实例
sdkwork-vm instance start <instance-id>
sdkwork-vm instance stop <instance-id>

# 查询能力
sdkwork-vm instance capabilities <instance-id>

# 发布 Workload
sdkwork-vm workload package build ./my-service
sdkwork-vm workload publish ./my-service.pkg

# 部署到实例
sdkwork-vm deploy create \
  --workload sample-api \
  --version 1.0.0 \
  --target <instance-id>

# 查询部署
sdkwork-vm deploy get <deployment-id>
```

------------------------------------------------------------------------

## 15. 数据模型与数据库需求

### 15.1 数据库原则

-   PostgreSQL 是控制面的权威数据库。
-   结构化字段使用关系表。
-   Provider 专有配置使用 JSONB，并通过 Schema 校验。
-   大文件、镜像、制品、备份和快照元数据之外的二进制内容存放在对象存储或专用存储系统。
-   关键业务数据支持软删除和审计。
-   所有业务表具备 tenant_id / project_id（适用时）。
-   重要查询建立组合索引，按租户和项目进行数据访问约束。

### 15.2 核心表

**组织与权限** - organizations - projects - users - roles -
permissions - role_bindings - resource_quotas

**基础设施** - clusters - nodes - providers - provider_credentials -
runtime_engines - runtime_profiles - resource_pools

**计算实例** - compute_instances - instance_specs - instance_status -
instance_operations - instance_events - instance_processes - volumes -
volume_attachments - networks - network_attachments - images -
image_versions - instance_templates - snapshots - backups -
execution_sessions

**部署** - workloads - workload_versions - workload_dependencies -
deployment_packages - deployment_artifacts - deployments -
deployment_targets - deployment_steps - deployment_revisions -
deployment_executions - deployment_logs - deployment_rollbacks

**访问与 Agent** - access_sessions - guest_agents -
guest_agent_commands - guest_agent_heartbeats - node_agents

**平台运维** - tasks - task_attempts - events - audit_logs -
metrics_records（或外部时序系统引用） - notifications

------------------------------------------------------------------------

## 16. Rust 工程与模块规划

### 16.1 技术选型

  模块            技术建议
  --------------- -----------------------------------
  核心语言        Rust
  Async Runtime   Tokio
  HTTP API        Axum
  序列化          Serde
  数据库访问      SQLx
  数据库          PostgreSQL
  消息与事件      NATS JetStream
  缓存            Redis
  对象存储        S3 / MinIO
  RPC             Tonic gRPC（内部/插件协议适用时）
  日志与追踪      tracing + OpenTelemetry
  指标            Prometheus
  Web 前端        React + TypeScript
  API 文档        OpenAPI

### 16.2 Workspace 结构

``` text
sdkwork-vm/
├── Cargo.toml
├── crates/
│   ├── sdkwork-vm-core/
│   ├── sdkwork-vm-domain/
│   ├── sdkwork-vm-spec/
│   ├── sdkwork-vm-protocol/
│   ├── sdkwork-vm-capability/
│   ├── sdkwork-vm-compute/
│   ├── sdkwork-vm-lifecycle/
│   ├── sdkwork-vm-scheduler/
│   ├── sdkwork-vm-provider/
│   ├── sdkwork-vm-provider-qemu/
│   ├── sdkwork-vm-provider-libvirt/
│   ├── sdkwork-vm-provider-docker/
│   ├── sdkwork-vm-provider-containerd/
│   ├── sdkwork-vm-provider-firecracker/
│   ├── sdkwork-vm-provider-kubernetes/
│   ├── sdkwork-vm-provider-proxmox/
│   ├── sdkwork-vm-provider-vmware/
│   ├── sdkwork-vm-provider-hyperv/
│   ├── sdkwork-vm-access/
│   ├── sdkwork-vm-access-ssh/
│   ├── sdkwork-vm-access-sftp/
│   ├── sdkwork-vm-access-winrm/
│   ├── sdkwork-vm-access-guest-agent/
│   ├── sdkwork-vm-guest-agent/
│   ├── sdkwork-vm-guest-protocol/
│   ├── sdkwork-vm-workload/
│   ├── sdkwork-vm-deployment/
│   ├── sdkwork-vm-artifact/
│   ├── sdkwork-vm-package/
│   ├── sdkwork-vm-release/
│   ├── sdkwork-vm-rollback/
│   ├── sdkwork-vm-image/
│   ├── sdkwork-vm-storage/
│   ├── sdkwork-vm-network/
│   ├── sdkwork-vm-snapshot/
│   ├── sdkwork-vm-execution/
│   ├── sdkwork-vm-console/
│   ├── sdkwork-vm-monitoring/
│   ├── sdkwork-vm-security/
│   ├── sdkwork-vm-event/
│   ├── sdkwork-vm-task/
│   ├── sdkwork-vm-api/
│   ├── sdkwork-vm-server/
│   ├── sdkwork-vm-client/
│   └── sdkwork-vm-cli/
├── apps/
│   ├── vm-server/
│   ├── vm-node-agent/
│   ├── vm-guest-agent/
│   └── vm-cli/
├── schemas/
│   ├── instance/
│   ├── runtime/
│   ├── workload/
│   ├── deployment/
│   └── protocol/
├── migrations/
├── plugins/
├── docs/
└── tests/
```

### 16.3 Trait 设计要求

核心领域 Trait 应保持小而稳定。不要定义一个包含所有可选方法的巨大
Provider Trait。建议拆分：

-   `RuntimeProvider`
-   `InstanceCreator`
-   `InstanceLifecycle`
-   `InstanceInspector`
-   `InstanceSnapshotter`
-   `InstanceMigrator`
-   `InstanceConsole`
-   `InstanceMetrics`
-   `InstanceExec`
-   `InstanceFileTransfer`
-   `GuestAgentTransport`
-   `WorkloadInstaller`
-   `ServiceManager`
-   `ArtifactTransport`

Provider 通过能力注册声明实现了哪些 Trait
能力，平台根据能力选择执行路径。

------------------------------------------------------------------------

## 17. 非功能需求

### 17.1 可用性与可靠性

-   控制面服务支持无状态横向扩展。
-   任务执行器支持多副本和任务租约。
-   任务失败后可恢复，避免重复创建资源。
-   Provider 暂时不可用时，平台保留任务和错误状态。
-   控制面重启后能够恢复未完成任务并执行对账。
-   数据库定期备份并验证恢复流程。

### 17.2 性能与规模

首版建议目标（需通过压测确认）： - 支持至少 10,000 条实例元数据记录。 -
支持至少 1,000 个受管实例的状态同步。 - API 常规查询 P95 小于
500ms（不含外部 Provider 慢查询）。 - 控制面任务队列支持横向扩展。 -
文件传输支持分块、断点续传和并发限制。 - 指标采集周期可配置，避免对
Guest 和 Provider 造成过载。

### 17.3 可观测性

-   统一结构化日志。
-   Trace ID / Task ID / Instance ID 贯穿调用链。
-   Provider 调用耗时、错误率和超时率可观测。
-   生命周期任务和部署任务有独立指标。
-   Agent 心跳、版本和在线率可查询。
-   支持审计日志导出。

### 17.4 可维护性与兼容性

-   Provider 协议有明确版本号。
-   Schema 有迁移策略。
-   API 保持向后兼容或通过版本升级管理破坏性变化。
-   Provider 具备模拟器和契约测试。
-   Linux/Windows Guest 的行为差异通过能力和平台适配表达。

------------------------------------------------------------------------

## 18. 研发实施计划

### Phase 0：基础工程与领域模型

交付： - Rust Workspace - Domain / Core / Spec - Compute Instance
Schema - Capability Schema - PostgreSQL Migration - Task / Event
基础设施 - API 基础框架 - 多租户和项目权限骨架

验收： - 可创建、查询、更新统一实例元数据。 -
能记录异步任务、状态和审计。 - Schema 有版本管理和校验。

### Phase 1：单机计算与基础生命周期（P0）

交付： - QEMU/KVM + libvirt Provider - Docker Provider - Linux Node
Agent - 实例创建、启动、停止、重启、删除、Inspect -
镜像、Volume、Network 基础管理 - Capability Registry - 任务执行和状态
Reconcile - Web Console 实例管理

验收： - 用户可在同一控制台创建并管理 KVM VM 和 Docker 容器。 -
实例状态来自真实 Provider 查询。 - 不支持的操作有明确提示。 -
任务超时和控制面重启后可以恢复对账。

### Phase 2：实例内部访问与部署引擎（P0）

交付： - SSH / SFTP Access Provider - SDKWORK Guest Agent Linux 版本 -
Guest OS Discovery - Workload / Deployment Package Schema - Artifact
Manager - 文件、目录、脚本、应用、服务部署 - 配置注入 - 健康检查 -
部署版本记录 - 基础回滚 - 部署 Web Console、API、CLI

验收： - 从控制台创建 VM 后，可自动建立访问通道。 - 能将一个标准
Deployment Package 部署到 VM。 - 能向已有 VM 或 Docker
容器部署文件和脚本。 - 可查看每个步骤的日志和结果。 -
部署失败时能按策略恢复到上一个应用版本。

### Phase 3：多节点与更多 Runtime（P1）

交付： - 多节点调度 - containerd - Firecracker - Cloud Hypervisor -
Incus - Kubernetes Provider - Kata / gVisor（按适配条件） - 快照和恢复 -
批量部署 - 并发与失败阈值控制 - Windows Guest Access / Agent 逐步交付

验收： - 可跨节点管理实例。 - 多种 Runtime 能通过统一 API
完成其支持的生命周期操作。 - 批量部署可控制并发和失败比例。 - Windows
Guest 能完成约定范围内的发现、文件和应用部署。

### Phase 4：企业虚拟化与云 Provider（P2）

交付： - Proxmox - OpenStack - VMware vCenter - Hyper-V - Xen/XCP-ng -
AWS / Azure / GCP - 阿里云 / 腾讯云 / 华为云 - 迁移、备份、恢复 -
企业配额和成本统计 - 高可用与节点疏散

验收： - 外部 Provider 资源可纳入统一资源视图。 - 能力矩阵准确反映不同
Provider 的限制。 - 外部凭证具备安全存储和轮换机制。

### Phase 5：AI Sandbox 与高级工作负载（P3）

交付： - OpenSandbox 类 Provider - Agent Runtime 模板 - Browser /
Desktop Instance - WASM Runtime - Fork / Checkpoint - 自动销毁策略 - 多
Agent 批量环境调度 - 高级发布策略

验收： - 可按模板创建短生命周期 Agent Sandbox。 - 可注入 Agent
工作空间和配置。 - 任务结束后按策略保存产物并回收资源。 - 不同 Sandbox
Provider 可通过统一 API 使用其真实支持的能力。

------------------------------------------------------------------------

## 19. 第一版验收标准

第一版完成必须同时满足：

1.  使用 Rust 构建控制面核心服务。
2.  使用 PostgreSQL 保存租户、项目、实例、任务和部署元数据。
3.  具备多租户和项目级权限边界。
4.  至少完成 QEMU/KVM + libvirt Provider。
5.  至少完成 Docker Provider。
6.  支持统一实例创建、启动、停止、重启、删除和 Inspect。
7.  支持异步任务、幂等键、任务日志和失败恢复。
8.  能够声明并查询 Provider 能力。
9.  至少具备 SSH/SFTP 和 Linux Guest Agent 两种访问方式中的可用路径。
10. 能部署文件、目录、脚本和一个应用型 Workload。
11. 支持配置注入、服务启动和健康检查。
12. 支持部署版本记录和基础回滚。
13. Web Console 可以查看实例、任务、Workload、Deployment 和日志。
14. API 与 CLI 可以完成核心创建和部署流程。
15. 所有敏感操作具备权限校验和审计记录。

**端到端验收用例：**

用户登录平台 → 创建 Linux VM → 等待 VM Running → 建立 Guest 访问 → 发现
OS/架构 → 上传 Deployment Package → 校验制品 → 安装依赖 → 安装应用 →
写入配置 → 注册并启动服务 → 执行健康检查 → 标记部署成功 → 发布新版本 →
部署失败时执行回滚 → 在控制台查看完整任务与审计记录。

------------------------------------------------------------------------

## 20. 产品决策与约束

  编号   决策
  ------ ---------------------------------------------------------
  P001   核心后端、Node Agent、Guest Agent 使用 Rust
  P002   使用统一 Compute Instance 领域模型
  P003   Runtime Provider 与 Deployment Provider 解耦
  P004   生命周期操作由 Capability 驱动
  P005   支持单机、集群、私有云和公有云演进
  P006   Linux 与 Windows Guest 均纳入架构支持范围
  P007   建立独立 Instance Access Layer
  P008   自研轻量 SDKWORK Guest Agent
  P009   建立统一 Workload / Deployment Schema
  P010   部署具备版本、健康检查和回滚能力
  P011   所有耗时操作任务化、可观测、可审计
  P012   Provider 可扩展，优先采用稳定进程间协议作为外部插件边界
  P013   PostgreSQL 作为控制面权威数据库
  P014   从第一版建立多租户、项目隔离和资源配额模型
  P015   权限、凭证、安全策略和审计作为平台基础能力

------------------------------------------------------------------------

## 21. 风险与应对

  -----------------------------------------------------------------------------------
  风险                     影响                    应对措施
  ------------------------ ----------------------- ----------------------------------
  不同 Runtime             统一 API 产生错误预期   能力声明、Provider
  生命周期语义不一致                               原生状态保留、明确语义差异

  Guest 内访问方式碎片化   部署适配成本高          独立 Access Layer + Guest Agent +
                                                   标准协议

  Provider API             操作失败                版本兼容矩阵、契约测试、Provider
  不稳定或版本差异                                 健康检查

  外部操作超时但实际成功   重复创建或错误状态      幂等键、Inspect
                                                   对账、任务结果未知状态

  部署脚本不具备跨 OS 能力 部署失败                OS/Arch 匹配、脚本类型声明、预检查

  应用回滚无法恢复数据     数据损坏                区分应用回滚、实例快照和数据恢复

  多租户凭证泄漏           越权访问                Secret 引用、短期凭证、mTLS、审计

  首版范围过大             交付延期                先交付 KVM + Docker + Linux
                                                   Guest + 基础部署闭环
  -----------------------------------------------------------------------------------

------------------------------------------------------------------------

## 22. 结语

SDKWORK VM
的核心不是再造一个虚拟化软件，而是建立一个面向异构计算基础设施的统一管理和交付平台。

平台必须同时解决两个问题：

-   **Compute as a Service：**
    用户可以统一创建、管理和运维不同类型的计算实例。
-   **Deployment as a Service：**
    用户可以统一将文件、应用、服务、脚本、开发环境和 AI Agent
    部署到这些实例中。

通过统一领域模型、能力驱动的 Provider、独立访问层、Rust Guest Agent
和标准化 Workload Deployment Engine，SDKWORK VM 将成为 SDKWORK
智能云基础设施体系中的通用计算环境管理底座。

Status: active
Owner: sdkwork-vm
Application: sdkwork-vm
Updated: 2026-11-28
Specs: REQUIREMENTS_SPEC.md, DOCUMENTATION_SPEC.md

## Product Goals And Scope / 产品目标与范围补充

The attached PRD remains the product baseline. The linked commercial-readiness shard records the additional ownership, multi-target, provider-matrix and release-gate requirements without replacing the baseline goals and scope.

## 23. Linked Product Requirements

- [商业化交付、应用平台与 Provider 分阶段扩展](PRD-commercial-platform-and-provider-readiness.md) extends this baseline with ownership, measurable release gates, and the staged AWS and Alibaba Cloud capability matrix. See [REQ-2026-0002](../requirements/REQ-2026-0002-commercial-cloud-provider-readiness.md), [ADR-20261128-deployment-compute-vm-ownership.md](../../architecture/decisions/ADR-20261128-deployment-compute-vm-ownership.md), and the [commercial-readiness roadmap](../roadmap/ROADMAP-2026-0001-commercial-provider-expansion.md).

## 24. Normative Ownership And Interpretation

This section is normative for interpreting the attached PRD baseline where its early single-repository model conflicts with the accepted cross-repository product architecture. The requirements for a unified user experience, asynchronous lifecycle operations, auditability, runtime capabilities, workload delivery, health checks, rollback, Console, API, and CLI remain product goals. These goals do not transfer another system's master-data ownership to SDKWORK VM.

| Baseline wording or section | Normative product meaning | Authority and implementation owner |
| --- | --- | --- |
| Sections 1, 4 and 6 “Compute Lifecycle Engine”, Instance API, scheduler, task service and reconciliation | SDKWORK VM implements the provider-execution/runtime adapter called by Compute. The adapter accepts an already-authorized operation and returns a truthful observation or sanitized error. Scheduling, durable operation acceptance, retries, lease/fencing and final desired/observed state transitions remain Compute behavior. | `sdkwork-compute` owns the resource and lifecycle contract. `sdkwork-vm` implements Runtime Provider and Guest execution behind that contract. |
| Section 5 resource hierarchy, node, pool and Compute Instance fields | These are user-visible concepts and references to resources owned by Compute. VM may use scoped opaque identifiers and temporary execution context, but may not create competing node, pool, instance, allocation, quota or scheduler master records. | Compute owns pool, quota/offer, node, instance, allocation, placement and durable task records. |
| Sections 8 and 9 access sessions, Node Agent and Guest Agent | VM implements only the agent/access protocols and execution evidence assigned to the VM runtime boundary. Any long-running operation's durable task, lease, authorization decision and lifecycle audit remain with its owning control plane. | Compute owns lifecycle-task authority. VM owns versioned runtime/Guest protocol implementations and provider observations. |
| Section 10 Workload, package and Deployment state | Deployments application package/release and App deployment/rollout are upstream records. VM may execute an authorized release digest in a Compute-selected runtime and return correlated steps, logs/health references and failure evidence. VM must not create a parallel App Deployment, rollout or customer-visible release revision. | Deployments owns App/package/release/channel/application deployment and rollout. Compute owns the associated compute lifecycle task. VM owns provider/guest execution. |
| Sections 13, 14 and 15 Console, API/CLI and database model | A unified management surface composes authorized owner APIs and identifies each field's source and freshness. Local VM persistence is restricted to approved provider configuration/secret references and scoped execution evidence. Product examples such as `compute_instances`, `compute_nodes`, `tasks`, `deployments` or a local scheduler are not authority to add VM-owned copies of those records. | IAM owns identity/permission. Deployments owns app delivery. Compute owns compute resources/tasks. VM owns provider/guest execution. |
| Section 19 first-release persistence and acceptance | The requested workflow must exist across the owning services and pass end-to-end tests. VM must not satisfy this acceptance by storing foreign tenant/project, compute instance, task or App rollout master records locally. | Each owning service persists and exposes its own records through an approved contract. |

When a baseline example appears inconsistent with this section, the accepted [Deployments/Compute/VM ownership ADR](../../architecture/decisions/ADR-20261128-deployment-compute-vm-ownership.md) and this section govern implementation. The [commercial-readiness PRD extension](PRD-commercial-platform-and-provider-readiness.md) provides measurable support stages and provider matrices. A requested behavior is not commercially supported until its owner contract, real-provider tests, security authorization and applicable release gates pass.
