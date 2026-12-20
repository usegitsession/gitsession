# gitsession installer for Windows (PowerShell 5.1 or 7).
#
#   irm https://usegitsession.github.io/install.ps1 | iex
#   irm https://github.com/usegitsession/gitsession/releases/latest/download/install.ps1 | iex
#
# Downloads the gitsession release for Windows from
# https://github.com/usegitsession/gitsession/releases, checks its SHA-256, puts
# gitsession.exe in %LOCALAPPDATA%\Programs\gitsession, adds that folder to your PATH,
# and adds one line to your PowerShell profile (gitsession init --install) so every new
# PowerShell can switch accounts.
#
# Settings (environment variables, set before running):
#   $env:GITSESSION_VERSION = 'v0.1.0'       the release (default: the latest)
#   $env:GITSESSION_BIN_DIR = 'C:\tools'     where gitsession.exe goes
#   $env:GITSESSION_NO_SHELL_SETUP = '1'     don't touch the PowerShell profile
#   $env:GITSESSION_BASE_URL = 'https://...' download from here instead of GitHub

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = 'usegitsession/gitsession'

function Fail($message) {
    Write-Host "gitsession install: $message" -ForegroundColor Red
    throw "gitsession install: $message"
}

$arch = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
# ARM64 Windows runs x64 programs too.
if ($arch -ne 'AMD64' -and $arch -ne 'ARM64') { Fail "there is no gitsession build for $arch Windows" }

$asset = 'gitsession-windows-x64.zip'
$version = if ($env:GITSESSION_VERSION) { $env:GITSESSION_VERSION } else { 'latest' }
if ($env:GITSESSION_BASE_URL) {
    $base = $env:GITSESSION_BASE_URL.TrimEnd('/')
} elseif ($version -eq 'latest') {
    $base = "https://github.com/$Repo/releases/latest/download"
} else {
    $base = "https://github.com/$Repo/releases/download/$version"
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("gitsession-" + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "Downloading gitsession ($version, windows-x64)..."
    $zip = Join-Path $tmp $asset
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile $zip
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset.sha256" -OutFile "$zip.sha256"
    } catch {
        Fail "could not download $base/$asset ($($_.Exception.Message))"
    }
    $expected = ((Get-Content "$zip.sha256" -Raw).Trim() -split '\s+')[0].ToLower()
    $actual = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
    if ($actual -ne $expected) { Fail "the download is damaged (SHA-256 doesn't match); nothing was installed" }

    $unpacked = Join-Path $tmp 'x'
    Expand-Archive -Path $zip -DestinationPath $unpacked
    $new = Join-Path $unpacked 'gitsession.exe'
    if (-not (Test-Path $new)) { Fail "$asset has no gitsession.exe in it" }

    $binDir = if ($env:GITSESSION_BIN_DIR) { $env:GITSESSION_BIN_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\gitsession' }
    New-Item -ItemType Directory -Force -Path $binDir | Out-Null
    $exe = Join-Path $binDir 'gitsession.exe'
    # A gitsession.exe in use (git's credential helper) can't be overwritten, but can be
    # renamed out of the way.
    if (Test-Path $exe) {
        $old = "$exe.old"
        Remove-Item -Force $old -ErrorAction SilentlyContinue
        Move-Item -Force $exe $old
    }
    Copy-Item $new $exe
    Remove-Item -Force "$exe.old" -ErrorAction SilentlyContinue

    $installed = & $exe --version
    if ($LASTEXITCODE -ne 0) { Fail "the installed program doesn't run: $exe" }
    Write-Host "Installed $installed at $exe"

    # The folder on the user's PATH, for new terminals and for this one.
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @()
    if ($userPath) { $parts = $userPath -split ';' | Where-Object { $_ } }
    if ($parts -notcontains $binDir) {
        [Environment]::SetEnvironmentVariable('Path', (($parts + $binDir) -join ';'), 'User')
        Write-Host "Added $binDir to your PATH."
    }
    if (($env:Path -split ';') -notcontains $binDir) { $env:Path = "$env:Path;$binDir" }

    if ($env:GITSESSION_NO_SHELL_SETUP -ne '1') {
        # The profile of the PowerShell running this (5.1 and 7 keep theirs apart).
        $env:GITSESSION_STARTUP_FILE = $PROFILE
        & $exe init powershell --install
        $code = $LASTEXITCODE
        Remove-Item Env:GITSESSION_STARTUP_FILE
        if ($code -ne 0) { Write-Host "Could not set up PowerShell; run this later: gitsession init powershell --install" }
    }

    Write-Host ''
    Write-Host 'Open a new PowerShell, then:'
    Write-Host '  gitsession login                    sign in an account'
    Write-Host '  gitsession list active-accounts     the accounts signed in'
    Write-Host '  gitsession switch-account <name>    this terminal uses <name>'
    Write-Host '  gitsession help                     every command'
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
