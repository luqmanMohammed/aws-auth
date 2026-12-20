# Install or update aws-auth on Windows from the GitHub releases. Rerun it to update.
#
#   irm https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/install.ps1 | iex
#   & ([scriptblock]::Create((irm .../install.ps1))) -Version v0.7.0 -InstallDir C:\tools

param(
    [string]$Version = 'latest',
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\aws-auth')
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
# Windows PowerShell 5.1 still offers TLS 1.0 first, which GitHub refuses.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$repo = 'luqmanMohammed/aws-auth'
$asset = 'aws-auth_windows_x64.zip'

if ($PSVersionTable.PSVersion.Major -ge 6 -and -not $IsWindows) {
    throw 'aws-auth install: on Linux and macOS use install.sh'
}
if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw "aws-auth install: no release build for $env:PROCESSOR_ARCHITECTURE; build from source instead"
}

# The latest release is found through the web redirect rather than the API, which allows
# only 60 unauthenticated requests an hour per IP address.
$tag = if ($Version -eq 'latest') {
    $request = [Net.WebRequest]::Create("https://github.com/$repo/releases/latest")
    $request.Method = 'HEAD'
    $response = $request.GetResponse()
    try { $response.ResponseUri.Segments[-1] } finally { $response.Close() }
} else {
    "v$($Version.TrimStart('v'))"
}
if ($tag -notmatch '^v[0-9]') {
    throw 'aws-auth install: could not find the latest release'
}
$download = "https://github.com/$repo/releases/download/$tag"

$target = Join-Path $InstallDir 'aws-auth.exe'
if ((Test-Path $target) -and ((& $target --version 2>$null) -eq "aws-auth $($tag.TrimStart('v'))")) {
    Write-Host "aws-auth $tag is already installed at $target"
    return
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "Downloading aws-auth $tag (windows_x64)"
    $sums = Join-Path $tmp 'SHA256SUMS'
    Invoke-WebRequest -Uri "$download/SHA256SUMS" -OutFile $sums -UseBasicParsing
    $digest = Get-Content $sums | ForEach-Object {
        $hash, $name = -split $_
        if ("$name".TrimStart('*') -eq $asset) { $hash }
    } | Select-Object -First 1
    if (-not $digest) {
        throw "aws-auth install: release $tag has no $asset"
    }
    $zip = Join-Path $tmp $asset
    Invoke-WebRequest -Uri "$download/$asset" -OutFile $zip -UseBasicParsing
    if ((Get-FileHash -Algorithm SHA256 $zip).Hash -ne $digest) {
        throw "aws-auth install: checksum mismatch for $asset"
    }
    Expand-Archive -Path $zip -DestinationPath $tmp

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    # Windows will not overwrite a running exe, but it will rename one.
    $old = "$target.old"
    Remove-Item $old -Force -ErrorAction SilentlyContinue
    if (Test-Path $target) {
        Move-Item $target $old -Force
    }
    Move-Item (Join-Path $tmp 'aws-auth.exe') $target
    Write-Host "Installed aws-auth $tag to $target"
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($userPath -split ';') -notcontains $InstallDir) {
    $newPath = if ($userPath) { "$userPath;$InstallDir" } else { $InstallDir }
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
    Write-Host "Added $InstallDir to your user PATH; open a new terminal to use it"
}
