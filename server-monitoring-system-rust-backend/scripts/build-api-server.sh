#!/usr/bin/env bash
set -euo pipefail

# Build (and optionally push) the standalone `api-server` production image.
# Usage:
#   ./scripts/build-api-server.sh
#   IMAGE_TAG=v2.1.0 REGISTRY=ghcr.io/my-org PUSH=true ./scripts/build-api-server.sh

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

IMAGE_NAME="${IMAGE_NAME:-server-monitoring-api-server}"
IMAGE_TAG="${IMAGE_TAG:-latest}"
REGISTRY="${REGISTRY:-}"
PUSH="${PUSH:-false}"

FULL_IMAGE="${IMAGE_NAME}:${IMAGE_TAG}"
if [[ -n "${REGISTRY}" ]]; then
    FULL_IMAGE="${REGISTRY%/}/${FULL_IMAGE}"
fi

echo "==> Building ${FULL_IMAGE} using Dockerfile.api-server"
DOCKER_BUILDKIT=1 docker build \
    -f "${ROOT_DIR}/Dockerfile.api-server" \
    -t "${FULL_IMAGE}" \
    "${ROOT_DIR}"

if [[ "${PUSH}" == "true" ]]; then
    echo "==> Pushing ${FULL_IMAGE}"
    docker push "${FULL_IMAGE}"
fi

echo "==> Done: ${FULL_IMAGE}"
