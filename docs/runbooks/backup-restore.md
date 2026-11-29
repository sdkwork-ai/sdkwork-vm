# 备份与恢复范围

VM 目前没有运行中的生产服务或生产数据库。`vm_workload_execution` 是 Guest 执行证据存储，尚未承载生产租户工作负载；本仓库不维护 Compute 实例、分配、任务或 Deployments rollout 的主记录。

## 数据归属

- Compute 实例、分配、节点、调度和任务备份由 `sdkwork-compute` 的运维流程负责。
- App、制品、发布和 rollout 状态备份由 `sdkwork-deployments` 及 Drive 的运维流程负责。
- VM workload execution evidence 的 PostgreSQL 备份流程要随生产服务部署一同发布，目前没有生产备份集可恢复。

不要对未初始化的 VM schema 执行生产恢复。标准 `bin/backup.sh` 面向 Docker bundle，目前 VM 发布 profile 为 host-package，不能将其作为生产 VM 数据恢复流程。

恢复演练、RPO/RTO 和保留策略须在 VM 服务、PostgreSQL 高可用及 owner 系统备份契约发布后定义并验收。
