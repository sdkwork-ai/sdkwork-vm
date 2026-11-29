# 故障排查

## 控制台无法打开

```bash
pnpm exec sdkwork-app topology:validate
pnpm run dev:standalone
```

检查终端是否显示 `SDKWORK VM console preview listening`，并确认端口 `4173` 未被占用。停止当前开发会话使用 `pnpm stop`。

## Provider 或 Compute 请求失败

控制台的 VM 与 Compute 地址是可配置项。先在页面确认服务地址和租户范围，再检查对应服务的认证、授权、网络与健康状态。`401` 表示调用凭证无效或缺失，`403` 表示调用者范围与请求不符，`503` 表示授权或上游服务不可用。页面不会绕过服务端授权。

当前 VM 服务主机尚未以生产进程发布，Compute 数据也由 Compute 服务持有。不要在 VM 数据库中创建替代实例或任务记录。

## 打包或部署命令拒绝执行

`bin/apps-package.sh server` 和 `bin/apps-deploy.sh server install` 会在生产服务二进制未发布时 fail closed。这是当前发布门禁，诊断 CLI 不可作为服务包安装。
