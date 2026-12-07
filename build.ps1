# Builds the release blaze.exe, then the Windows setup file dist\blaze-setup-<version>.exe.
# Run build.cmd (it gets past Windows' default script policy), or this file directly.
# Needs Rust (cargo) and Inno Setup 6. Keep this file ASCII and PowerShell 5.1-friendly.

$ErrorActionPreference = 'Stop'

# Runs a program and stops the build if it fails. Cargo prints its progress on stderr, and
# PowerShell 5.1 turns that into errors when you redirect the output (for example
# `.\build.ps1 2>&1 | Tee-Object build.log`). So only the exit code decides.
function Invoke-Step([string]$what, [scriptblock]$command) {
    $ErrorActionPreference = 'Continue'
    & $command
    if ($LASTEXITCODE -ne 0) {
        throw "$what failed (exit code $LASTEXITCODE)"
    }
}

function Find-Iscc {
    $onPath = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($onPath) {
        return $onPath.Source
    }
    $folders = @(${env:ProgramFiles(x86)}, (Join-Path $env:LOCALAPPDATA 'Programs'))
    foreach ($folder in $folders) {
        if (-not $folder) {
            continue
        }
        $candidate = Join-Path $folder 'Inno Setup 6\ISCC.exe'
        if (Test-Path -LiteralPath $candidate) {
            return $candidate
        }
    }
    throw 'Inno Setup 6 not found. Install it from https://jrsoftware.org/isinfo.php'
}

Push-Location -LiteralPath $PSScriptRoot
try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'cargo not found. Install Rust from https://rustup.rs'
    }
    $iscc = Find-Iscc

    $metadata = Invoke-Step 'cargo metadata' { cargo metadata --no-deps --format-version 1 }
    $package = (($metadata -join "`n") | ConvertFrom-Json).packages |
        Where-Object { $_.name -eq 'blaze' }
    $version = $package.version
    if (-not $version) {
        throw 'could not read the blaze version from Cargo.toml'
    }
    Write-Host "Building Blaze $version"

    # Cargo reports where it wrote blaze.exe. CARGO_TARGET_DIR or a build target can put it
    # outside target\release, and packaging an older exe left there must never happen.
    $messages = Invoke-Step 'cargo build' {
        cargo build --release -p blaze --message-format=json-render-diagnostics
    }
    $exe = $messages |
        Where-Object { $_ -like '*"reason":"compiler-artifact"*' -and $_ -like '*"executable":"*' } |
        ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'blaze' } |
        Select-Object -Last 1 -ExpandProperty executable
    if (-not $exe) {
        throw 'cargo build did not say where it wrote blaze.exe'
    }
    Write-Host "Packaging $exe"

    Invoke-Step 'Inno Setup' {
        & $iscc /Qp "/DAppVersion=$version" "/DBlazeExe=$exe" 'installer\blaze.iss'
    }

    $setup = Join-Path $PSScriptRoot "dist\blaze-setup-$version.exe"
    if (-not (Test-Path -LiteralPath $setup)) {
        throw "Inno Setup finished but $setup is missing"
    }
    Write-Host ""
    Write-Host "Setup file: $setup"
}
finally {
    Pop-Location
}
