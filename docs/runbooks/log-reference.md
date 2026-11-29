# 日志参考

## 本地控制台预览

```bash
pnpm run dev:standalone
```

Node 静态预览服务器将启动信息写入当前终端。正常启动会出现 `SDKWORK VM console preview listening on http://127.0.0.1:4173`。静态资源读取没有独立访问日志。

## 请求错误

- `401`：检查 Bearer token 是否过期或未填写。
- `403`：检查调用者租户、主体、项目范围是否与 Compute 授权范围一致。
- `409`：检查幂等键、资源容量及任务当前状态。
- `503`：检查认证 authority 和上游服务可用性。

服务端 Problem Detail 的 `traceId` 应用于跨服务关联。当前 service-host 基础库仍使用静态 trace id，生产前必须替换为请求级 correlation middleware。不要在工单中记录访问令牌、私钥或制品授权凭据。

生产 VM 服务尚未组合为进程，因此目前没有 systemd 或生产容器日志流。
