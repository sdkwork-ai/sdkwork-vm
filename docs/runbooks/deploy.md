# SDKWORK VM 部署状态

当前可运行的是 PC/H5 静态控制台预览。认证服务主机尚未组合为可部署的生产二进制，发布清单保持禁用。

## 本地预览

```bash
pnpm install --frozen-lockfile
pnpm run dev:standalone
```

SDKWORK topology 输出 PC 控制台地址 `http://127.0.0.1:4173/apps/sdkwork-vm-pc/`，H5 地址为 `http://127.0.0.1:4173/apps/sdkwork-vm-h5/`。退出后执行 `pnpm stop` 清理本次开发会话。

cloud 开发模式启动同一个静态控制台预览，并读取 `etc/topology/cloud.development.env` 中的服务地址。

```bash
pnpm run dev:cloud
pnpm stop
```

## 生产部署

当前没有可部署的 VM 服务主机或客户端发布制品。SDKWORK `bin/apps-package.sh server` 与 `bin/apps-deploy.sh server install` 在服务主机二进制和 systemd 单元发布前会 fail closed。不要将 `sdkwork-vm-cli` 诊断工具作为控制平面安装。

升级、版本回滚和生产可用性检查要等可发布服务制品、认证组合、Compute worker 进程及健康探针通过验收后再启用。Compute 实例和任务状态由 `sdkwork-compute` 管理。
