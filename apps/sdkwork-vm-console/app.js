const state = {
  vmBaseUrl: localStorage.getItem("sdkwork.vm.vmBaseUrl") || "",
  computeBaseUrl: localStorage.getItem("sdkwork.vm.computeBaseUrl") || "",
  tenantId: localStorage.getItem("sdkwork.vm.tenantId") || "",
  ingressToken: sessionStorage.getItem("sdkwork.vm.ingressToken") || "",
  accessToken: sessionStorage.getItem("sdkwork.vm.accessToken") || sessionStorage.getItem("sdkwork.vm.token") || "",
  proxyEnabled: false,
};

const byId = (id) => document.getElementById(id);

function setMessage(message, tone = "neutral") {
  const element = byId("message");
  element.textContent = message;
  element.dataset.tone = tone;
}

function setJson(id, value) {
  byId(id).textContent = JSON.stringify(value, null, 2);
}

function headers() {
  const result = { Accept: "application/json" };
  if (state.ingressToken.trim()) result["X-SDKWork-Ingress-Token"] = state.ingressToken.trim();
  if (state.accessToken.trim()) result["Access-Token"] = state.accessToken.trim();
  return result;
}

function endpoint(service, path) {
  if (state.proxyEnabled) return `/__sdkwork/proxy/${service}${path}`;
  const baseUrl = service === "vm" ? state.vmBaseUrl : state.computeBaseUrl;
  return `${baseUrl.replace(/\/$/, "")}${path}`;
}

async function request(service, path, options = {}) {
  const response = await fetch(endpoint(service, path), {
    ...options,
    signal: options.signal || AbortSignal.timeout(15000),
    headers: { ...headers(), ...(options.headers || {}) },
  });
  const text = await response.text();
  let body;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = { raw: text };
  }
  if (!response.ok) {
    const detail = body?.detail || body?.title || `HTTP ${response.status}`;
    throw new Error(`${detail} (${response.status})`);
  }
  return body;
}

function saveConnection() {
  state.vmBaseUrl = byId("vmBaseUrl").value.trim();
  state.computeBaseUrl = byId("computeBaseUrl").value.trim();
  state.tenantId = byId("tenantId").value.trim();
  state.ingressToken = byId("ingressToken").value.trim();
  state.accessToken = byId("accessToken").value.trim();
  localStorage.setItem("sdkwork.vm.vmBaseUrl", state.vmBaseUrl);
  localStorage.setItem("sdkwork.vm.computeBaseUrl", state.computeBaseUrl);
  localStorage.setItem("sdkwork.vm.tenantId", state.tenantId);
  if (state.ingressToken) sessionStorage.setItem("sdkwork.vm.ingressToken", state.ingressToken);
  else sessionStorage.removeItem("sdkwork.vm.ingressToken");
  if (state.accessToken) sessionStorage.setItem("sdkwork.vm.accessToken", state.accessToken);
  else sessionStorage.removeItem("sdkwork.vm.accessToken");
  sessionStorage.removeItem("sdkwork.vm.token");
  setMessage("连接配置已保存", "success");
}

async function checkHealth() {
  saveConnection();
  const results = [];
  let failed = false;
  try {
    const body = await request("vm", "/healthz");
    results.push(`VM: ${body?.data?.status || body?.status || "ok"}`);
  } catch (error) {
    failed = true;
    results.push(`VM: ${error.message}`);
  }
  try {
    const response = await fetch(endpoint(
      "compute",
      "/internal/v3/api/compute/runtime-operations/__sdkwork-health-probe__",
    ), { headers: headers(), signal: AbortSignal.timeout(15000) });
    if (response.status === 404) results.push("Compute: reachable");
    else if (!response.ok) throw new Error(`HTTP ${response.status}`);
    else results.push("Compute: reachable");
  } catch (error) {
    failed = true;
    results.push(`Compute: ${error.message}`);
  }
  byId("healthValue").textContent = results.join("\n");
  setMessage(failed ? "健康检查存在失败" : "健康检查完成", failed ? "error" : "success");
}

async function loadProviders() {
  saveConnection();
  try {
    const body = await request("vm", "/internal/v3/api/vm/providers");
    const providers = body?.data || [];
    const rows = providers.map((provider) => `<tr><td>${escapeHtml(provider.providerType)}</td><td>${escapeHtml(provider.nodeId)}</td><td>${escapeHtml(provider.apiVersion)}</td><td><button class="text-button" data-node="${escapeHtml(provider.nodeId)}" data-provider="${escapeHtml(provider.providerType)}">查看能力</button></td></tr>`).join("");
    byId("providersBody").innerHTML = rows || `<tr><td colspan="4" class="empty">未返回已绑定 Provider</td></tr>`;
    document.querySelectorAll("[data-node]").forEach((button) => button.addEventListener("click", () => loadCapabilities(button.dataset.node, button.dataset.provider)));
    setJson("providerOutput", body);
    setMessage("Provider 清单已刷新", "success");
  } catch (error) {
    byId("providersBody").innerHTML = `<tr><td colspan="4" class="empty">${escapeHtml(error.message)}</td></tr>`;
    setMessage(`Provider 查询失败：${error.message}`, "error");
  }
}

async function loadCapabilities(nodeId, providerType) {
  try {
    const body = await request("vm", `/internal/v3/api/vm/nodes/${encodeURIComponent(nodeId)}/providers/${encodeURIComponent(providerType)}/capabilities`);
    setJson("providerOutput", body);
  } catch (error) {
    setJson("providerOutput", { error: error.message });
    setMessage(`能力查询失败：${error.message}`, "error");
  }
}

function createId(prefix) {
  const suffix = crypto.randomUUID ? crypto.randomUUID() : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `${prefix}-${suffix}`;
}

async function provision(event) {
  event.preventDefault();
  saveConnection();
  const now = Date.now();
  const operationId = byId("operationId").value.trim() || createId("operation");
  const body = {
    tenantId: state.tenantId,
    subjectId: byId("subjectId").value.trim(),
    projectId: byId("projectId").value.trim() || null,
    correlationId: createId("correlation"),
    taskId: byId("taskId").value.trim() || createId("task"),
    operationId,
    idempotencyKey: byId("idempotencyKey").value.trim() || createId("idempotency"),
    instanceId: byId("instanceId").value.trim() || createId("instance"),
    allocationId: byId("allocationId").value.trim() || createId("allocation"),
    consumerDomain: "custom",
    consumerRef: byId("consumerRef").value.trim(),
    purpose: "custom",
    providerType: byId("providerType").value.trim(),
    nodeId: byId("nodeId").value.trim() || null,
    nodeKind: byId("providerType").value.trim(),
    region: null,
    assuranceLevel: byId("assuranceLevel").value.trim(),
    requestedTarget: "in_process",
    vcpu: Number(byId("vcpu").value),
    memoryMb: Number(byId("memoryMb").value),
    diskMb: Number(byId("diskMb").value),
    image: byId("image").value.trim(),
    command: [],
    labels: {},
    deadlineUnixMs: now + 120000,
    leaseExpiresAt: null,
  };
  try {
    const response = await request("compute", "/internal/v3/api/compute/provision", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    setJson("provisionOutput", response);
    byId("operationLookup").value = operationId;
    setMessage("Compute 调度请求已提交", "success");
  } catch (error) {
    setJson("provisionOutput", { error: error.message });
    setMessage(`Compute 调度失败：${error.message}`, "error");
  }
}

async function lookupTask() {
  saveConnection();
  const operationId = byId("operationLookup").value.trim();
  if (!operationId) {
    setMessage("请输入 operation ID", "error");
    return;
  }
  try {
    const response = await request("compute", `/internal/v3/api/compute/runtime-operations/${encodeURIComponent(operationId)}`);
    setJson("taskOutput", response);
    setMessage("任务状态已刷新", "success");
  } catch (error) {
    setJson("taskOutput", { error: error.message });
    setMessage(`任务查询失败：${error.message}`, "error");
  }
}

function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>\"']/g, (character) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;", "'": "&#39;" }[character]));
}

async function boot() {
  try {
    const response = await fetch("/__sdkwork/config.json", { cache: "no-store" });
    if (response.ok) {
      const config = await response.json();
      state.vmBaseUrl ||= config.vmBaseUrl;
      state.computeBaseUrl ||= config.computeBaseUrl;
      state.proxyEnabled = config.proxyEnabled === true;
    }
  } catch {
    // Published static clients do not have the local preview config endpoint.
  }
  state.vmBaseUrl ||= "http://127.0.0.1:4810";
  state.computeBaseUrl ||= "http://127.0.0.1:4710";
  byId("vmBaseUrl").value = state.vmBaseUrl;
  byId("computeBaseUrl").value = state.computeBaseUrl;
  byId("vmBaseUrl").readOnly = state.proxyEnabled;
  byId("computeBaseUrl").readOnly = state.proxyEnabled;
  byId("tenantId").value = state.tenantId;
  byId("ingressToken").value = state.ingressToken;
  byId("accessToken").value = state.accessToken;
  byId("saveConnection").addEventListener("click", saveConnection);
  byId("healthCheck").addEventListener("click", checkHealth);
  byId("refreshProviders").addEventListener("click", loadProviders);
  byId("provisionForm").addEventListener("submit", provision);
  byId("lookupTask").addEventListener("click", lookupTask);
  byId("subjectId").value = "console-user";
  byId("consumerRef").value = "console-provisioning";
  byId("providerType").value = "docker";
  byId("assuranceLevel").value = "container";
  byId("vcpu").value = "1";
  byId("memoryMb").value = "512";
  byId("diskMb").value = "1024";
  byId("image").value = "busybox:1.36@sha256:73aaf090f3d85aa34ee199857f03fa3a95c8ede2ffd4cc2cdb5b94e566b11662";
}

window.addEventListener("DOMContentLoaded", () => void boot());
