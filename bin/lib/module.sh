#!/usr/bin/env bash
# module.sh — sdkwork-vm bin/ wiring (MODULE_BIN_SPEC.md §3).
# Scaffolded by sdkwork-specs/tools/scaffold-module-bin.mjs; replace the
# unwired hooks with the repository's canonical commands as they land.
# Every shared primitive comes from sdkwork-specs/bin/lib/sdkwork-common.sh.

SDKWORK_MODULE_ID="sdkwork-vm"
SDKWORK_IMAGE_NAME="sdkwork-vm-standalone"
SDKWORK_APP_TYPES="pc,h5,server"

# Operations wiring (OPERATIONS_SPEC.md): compose service carrying the health
# probe and its path; adjust to the module's compose file when it lands.
SDKWORK_PRIMARY_SERVICE="app"
SDKWORK_HEALTH_PATH="/healthz"
SDKWORK_CONFIG_ENV_SUBDIR="env"

# ----------------------------------------------------------------------------
# Container image (docker-image.sh build)
# ----------------------------------------------------------------------------
sdkwork_image_build() {
  local ref="$1" tag="$2"
  sdkwork_die "${SDKWORK_BIN_E_STATE}" \
    "sdkwork-vm has no canonical container build entrypoint wired yet; implement this hook against the repository's container build (MODULE_BIN_SPEC.md §4.1) before using bin/docker-image.sh build"
}

# ----------------------------------------------------------------------------
# Application build (apps-build.sh)
# ----------------------------------------------------------------------------
sdkwork_build_app() {
  local app_type="$1" environment="$2" profile="$3"
  case "${app_type}" in
    server)
      sdkwork_local_run cargo build --release ;;
    pc|h5)
      if [[ ! -f "${SDKWORK_MODULE_ROOT}/apps/sdkwork-vm-${app_type}/index.html" ]]; then
        sdkwork_die "${SDKWORK_BIN_E_STATE}" "the ${app_type} console entrypoint is missing"
      fi
      sdkwork_local_run node --check "${SDKWORK_MODULE_ROOT}/apps/sdkwork-vm-console/app.js" ;;
    *)
      sdkwork_die "${SDKWORK_BIN_E_ENV}" \
        "app type '${app_type}' has no wired build for sdkwork-vm; extend sdkwork_build_app with the repository's canonical runner (declared: ${SDKWORK_APP_TYPES})" ;;
  esac
}

# ----------------------------------------------------------------------------
# Application packaging (apps-package.sh)
# ----------------------------------------------------------------------------
sdkwork_package_app() {
  local app_type="$1" environment="$2" profile="$3" out="$4"
  case "${app_type}" in
    server)
      sdkwork_die "${SDKWORK_BIN_E_STATE}" \
        "sdkwork-vm has no composed standalone service binary yet; provider diagnostics are not a deployable control plane" ;;
    pc|h5)
      local staging="${SDKWORK_MODULE_ROOT}/target/package-staging/${SDKWORK_IMAGE_TAG_DEFAULT}/${profile}/${environment}/${app_type}"
      local app_root="${SDKWORK_MODULE_ROOT}/apps/sdkwork-vm-${app_type}"
      if [[ ! -f "${app_root}/index.html" ]]; then
        sdkwork_die "${SDKWORK_BIN_E_STATE}" "run: bin/apps-build.sh ${app_type} ${environment}:${profile}"
      fi
      mkdir -p "${staging}/apps/sdkwork-vm-${app_type}" "${staging}/apps/sdkwork-vm-console"
      sdkwork_run cp "${app_root}/index.html" "${staging}/apps/sdkwork-vm-${app_type}/index.html"
      sdkwork_run cp "${SDKWORK_MODULE_ROOT}/apps/sdkwork-vm-console/app.js" \
        "${staging}/apps/sdkwork-vm-console/app.js"
      sdkwork_run cp "${SDKWORK_MODULE_ROOT}/apps/sdkwork-vm-console/styles.css" \
        "${staging}/apps/sdkwork-vm-console/styles.css"
      local artifact_id
      if [[ "${app_type}" == "pc" ]]; then
        artifact_id="web-universal-dual-browser-tar-gz"
      else
        artifact_id="h5-universal-dual-mobile-tar-gz"
      fi
      sdkwork_tar_artifact "${staging}" \
        "${out}/${artifact_id}-${SDKWORK_IMAGE_TAG_DEFAULT}.tar.gz" ;;
    *)
      sdkwork_die "${SDKWORK_BIN_E_ENV}" \
        "unsupported app type '${app_type}' (declared: ${SDKWORK_APP_TYPES})" ;;
  esac
}

# ----------------------------------------------------------------------------
# Native installer packaging (apps-pkg-installer.sh, MODULE_BIN_SPEC.md §4.9)
# ----------------------------------------------------------------------------
sdkwork_installer_app() {
  local app_type="$1" platform="$2" environment="$3" profile="$4" out="$5" arch="$6" format="$7"
  case "${app_type}:${platform}:${format}" in
    server:linux:|server:linux:tar.gz)
      sdkwork_package_app server "${environment}" "${profile}" "${out}" ;;
    pc:*|h5:*)
      sdkwork_die "${SDKWORK_BIN_E_STATE}" \
        "${app_type} is a browser client; use bin/apps-package.sh ${app_type} ${environment}:${profile}" ;;
    server:*)
      sdkwork_die "${SDKWORK_BIN_E_STATE}" \
        "sdkwork-vm native installers currently support Linux tar.gz only (requested ${platform}/${format})" ;;
    *)
      sdkwork_die "${SDKWORK_BIN_E_ENV}" "unsupported app type '${app_type}'" ;;
  esac
}

# ----------------------------------------------------------------------------
# Application deployment (apps-deploy.sh)
# ----------------------------------------------------------------------------
sdkwork_deploy_app() {
  local app_type="$1" action="$2" environment="$3" profile="$4" host="$5"
  case "${app_type}" in
    pc|h5)
      sdkwork_die "${SDKWORK_BIN_E_STATE}" \
        "${app_type} publication and rollout require the Deployments artifact delegation and observation contracts" ;;
    server)
      case "${action}" in
        status)
          sdkwork_die "${SDKWORK_BIN_E_STATE}" \
            "sdkwork-vm standalone service health cannot be checked until the service-host binary is packaged" ;;
        install|upgrade|rollback)
          sdkwork_die "${SDKWORK_BIN_E_STATE}" \
            "sdkwork-vm package deployment is fail-closed until the authenticated service-host binary and systemd unit are published" ;;
        *)
          sdkwork_die "${SDKWORK_BIN_E_USAGE}" "unsupported deployment action '${action}'" ;;
      esac ;;
    *)
      sdkwork_die "${SDKWORK_BIN_E_ENV}" "unsupported app type '${app_type}'" ;;
  esac
}
