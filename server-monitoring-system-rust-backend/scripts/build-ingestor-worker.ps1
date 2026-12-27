param(
    [string]$ImageName = "server-monitoring-ingestor-worker",
    [string]$ImageTag = "latest",
    [string]$Registry = "",
    [switch]$Push
)

$ErrorActionPreference = "Stop"
$RootDir = Resolve-Path (Join-Path $PSScriptRoot "..")

$FullImage = if ([string]::IsNullOrWhiteSpace($Registry)) {
    "${ImageName}:${ImageTag}"
} else {
    "$($Registry.TrimEnd('/'))/${ImageName}:${ImageTag}"
}

Write-Host "==> Building $FullImage using Dockerfile.ingestor-worker"
$env:DOCKER_BUILDKIT = "1"
docker build `
    -f (Join-Path $RootDir "Dockerfile.ingestor-worker") `
    -t $FullImage `
    $RootDir

if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if ($Push) {
    Write-Host "==> Pushing $FullImage"
    docker push $FullImage
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host "==> Done: $FullImage"
