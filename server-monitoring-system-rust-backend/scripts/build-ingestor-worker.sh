#!/usr/bin/env bash
set -euo pipefail

# Build (and optionally push) the standalone `ingestor-worker` production image.
# Usage:
#   ./scripts/build-ingestor-worker.sh
#   IMAGE_TAG=v2.1.0 REGISTRY=ghcr.io/my-org PUSH=true ./scripts/build-ingestor-worker.sh

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

IMAGE_NAME="${IMAGE_NAME:-server-monitoring-ingestor-worker}"
IMAGE_TAG="${IMAGE_TAG:-latest}"
REGISTRY="${REGISTRY:-}"
PUSH="${PUSH:-false}"

FULL_IMAGE="${IMAGE_NAME}:${IMAGE_TAG}"
if [[ -n "${REGISTRY}" ]]; then
    FULL_IMAGE="${REGISTRY%/}/${FULL_IMAGE}"
fi

echo "==> Building ${FULL_IMAGE} using Dockerfile.ingestor-worker"
DOCKER_BUILDKIT=1 docker build \
    -f "${ROOT_DIR}/Dockerfile.ingestor-worker" \
    -t "${FULL_IMAGE}" \
    "${ROOT_DIR}"

if [[ "${PUSH}" == "true" ]]; then
    echo "==> Pushing ${FULL_IMAGE}"
    docker push "${FULL_IMAGE}"
fi

echo "==> Done: ${FULL_IMAGE}"
