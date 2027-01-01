$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$project = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $project
if (-not (Test-Path -LiteralPath 'dist/index.html' -PathType Leaf)) {
    throw 'The frontend build workspace was not attached.'
}

function Invoke-Checked($Executable, [string[]]$Arguments) {
    & $Executable @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Executable failed with exit code $LASTEXITCODE" }
}

$tools = Join-Path $env:TEMP ("rove-circleci-tools-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tools | Out-Null

# Use the same Node major as the frontend and avoid changing the machine PATH.
$node = Get-Command node.exe -ErrorAction SilentlyContinue
if (-not $node -or (& $node.Source --version) -notmatch '^v22[.]') {
    $version = '22.22.0'
    $file = "node-v$version-win-x64.zip"
    $base = "https://nodejs.org/dist/v$version"
    $archive = Join-Path $tools $file
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$file" -OutFile $archive
    $sums = (Invoke-WebRequest -UseBasicParsing -Uri "$base/SHASUMS256.txt").Content
    $pattern = '(?m)^([a-f0-9]{64})  ' + [regex]::Escape($file) + '\s*$'
    $match = [regex]::Match($sums, $pattern)
    if (-not $match.Success -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $match.Groups[1].Value) {
        throw 'Node.js package checksum mismatch.'
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $tools
    $nodePath = Join-Path $tools "node-v$version-win-x64"
    $env:Path = "$nodePath;$env:Path"
}

$rustup = Join-Path $env:USERPROFILE '.cargo/bin/rustup.exe'
if (-not (Test-Path -LiteralPath $rustup -PathType Leaf)) {
    # Provision on the CircleCI VM, not on the developer's machine.
    if ($env:CIRCLECI -ne 'true') { throw 'Rustup is required.' }
    Invoke-Checked 'choco.exe' @('install', 'rustup.install', '-y', '--no-progress')
}
Invoke-Checked $rustup @('toolchain', 'install', '1.99.1', '--profile', 'minimal')
$env:Path = "$(Split-Path -Parent $rustup);$env:Path"
$env:RUSTUP_TOOLCHAIN = '1.99.1'
$env:RUSTFLAGS = '-C target-feature=+crt-static'

$inno = Join-Path $tools 'innosetup.zip'
Invoke-WebRequest -UseBasicParsing -Uri 'https://api.nuget.org/v3-flatcontainer/tools.innosetup/6.7.3/tools.innosetup.6.7.3.nupkg' -OutFile $inno
if ((Get-FileHash -LiteralPath $inno -Algorithm SHA256).Hash -ne 'F780898E402FF80612CC8D9FCB8C6E02932BD1CB4C900FFDAA31F9341CFB49F4') {
    throw 'Inno Setup package checksum mismatch.'
}
$innoRoot = Join-Path $tools 'inno'
Expand-Archive -LiteralPath $inno -DestinationPath $innoRoot

# CircleCI job numbers are not GitLab Canary pipeline numbers.
$env:ROVE_CANARY_COMMIT = $null
if ($env:CIRCLE_BRANCH -eq 'main' -and -not $env:CIRCLE_TAG) {
    if ($env:CIRCLE_SHA1 -notmatch '^[a-fA-F0-9]{40}$') { throw 'Missing CircleCI commit.' }
    $env:ROVE_CANARY_COMMIT = $env:CIRCLE_SHA1
}
$env:ROVE_CANARY_RUN = $null
$env:ROVE_CANARY_ATTEMPT = $null
$target = 'x86_64-pc-windows-msvc'
Invoke-Checked 'cargo.exe' @('build', '--release', '--locked', '--manifest-path', 'native/Cargo.toml', '--target', $target)
& (Join-Path $PSScriptRoot 'installer.ps1') -SkipBuild -CompilerPath (Join-Path $innoRoot 'tools/ISCC.exe')
& (Join-Path $PSScriptRoot 'package.ps1') -ExecutablePath "native/target/$target/release/rove.exe"
Invoke-Checked 'node.exe' @('scripts/circleci-package-manifest.mjs', 'windows')
