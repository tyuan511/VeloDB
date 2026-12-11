param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$OutputDirectory,
    [string]$Target = 'x86_64-pc-windows-msvc'
)
$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$') {
    throw "Expected a version in X.Y.Z format, got $Version."
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$binaryDir = Join-Path $repoRoot "target/$Target/release"
$binaries = @((Join-Path $binaryDir 'velodeck.exe'), (Join-Path $binaryDir 'velodeck-mcp.exe'))
foreach ($binary in $binaries) {
    if (-not (Test-Path $binary)) {
        throw "Expected a built binary at $binary."
    }
}

if (-not (Test-Path $OutputDirectory)) {
    New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
}

$name = "VeloDeck-v$Version-windows-x86_64.zip"
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ("velodeck-package-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $staging | Out-Null
try {
    $files = $binaries + @((Join-Path $repoRoot 'README.md'))
    $staged = foreach ($file in $files) {
        $destination = Join-Path $staging (Split-Path -Leaf $file)
        Copy-Item $file $destination
        $destination
    }
    $archive = Join-Path $OutputDirectory $name
    Compress-Archive -Path $staged -DestinationPath $archive -Force
    Write-Output "Created $archive"
}
finally {
    Remove-Item -Recurse -Force $staging -ErrorAction SilentlyContinue
}
