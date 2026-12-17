#requires -Version 5.1
[CmdletBinding()]
param(
    [string]$PythonExe = "",
    [string]$SelfTestWav = "",
    [switch]$Clean
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Force UTF-8 for console output and Python child processes. Keep this script
# ASCII-only so Windows PowerShell 5.1 parses it correctly without a BOM.
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
try { [Console]::InputEncoding = $Utf8NoBom } catch { }
try { [Console]::OutputEncoding = $Utf8NoBom } catch { }
$OutputEncoding = $Utf8NoBom
$env:PYTHONUTF8 = "1"
$env:PYTHONIOENCODING = "utf-8"
$env:PIP_DISABLE_PIP_VERSION_CHECK = "1"

$ScriptDir = $PSScriptRoot
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir "..\..")).Path
$ScriptsDir = Join-Path $RepoRoot "scripts"
$LockFile = Join-Path $ScriptDir "requirements-worker.lock"
$SpecFile = Join-Path $ScriptDir "mora-worker.spec"
$CollectLicenses = Join-Path $ScriptDir "collect_licenses.py"

if (-not (Test-Path -LiteralPath (Join-Path $ScriptsDir "ingest_worker.py") -PathType Leaf)) {
    throw "Worker script missing under $ScriptsDir. Run this script from a Mora repository checkout."
}
if (-not (Test-Path -LiteralPath $LockFile -PathType Leaf)) {
    throw "Locked requirements file missing: $LockFile"
}
if (-not (Test-Path -LiteralPath $SpecFile -PathType Leaf)) {
    throw "PyInstaller spec missing: $SpecFile"
}

function Test-Python312Command {
    param([string]$Exe, [string[]]$PrefixArgs)
    try {
        $probeArgs = @()
        if ($PrefixArgs) { $probeArgs += $PrefixArgs }
        $probeArgs += @(
            "-c",
            "import sys, struct; sys.stdout.write('%d.%d %d %s' % (sys.version_info[0], sys.version_info[1], struct.calcsize('P') * 8, sys.platform))"
        )
        $raw = & $Exe @probeArgs 2>$null
        if ($LASTEXITCODE -ne 0) { return $false }
        $text = (($raw | Out-String).Trim())
        return ($text -eq "3.12 64 win32")
    } catch {
        return $false
    }
}

$PythonExeResolved = $null
$PythonPrefixArgs = @()
$candidateSpecs = @()
if ($PythonExe) {
    $candidateSpecs += ,@($PythonExe)
}
$candidateSpecs += ,@("py", "-3.12")
$candidateSpecs += ,@("python3.12")
$candidateSpecs += ,@("python")

foreach ($candidate in $candidateSpecs) {
    $exe = [string]$candidate[0]
    $prefix = @()
    if ($candidate.Count -gt 1) {
        $prefix = @($candidate[1..($candidate.Count - 1)])
    }
    if (Test-Python312Command -Exe $exe -PrefixArgs $prefix) {
        $PythonExeResolved = $exe
        $PythonPrefixArgs = $prefix
        break
    }
}

if (-not $PythonExeResolved) {
    throw "Python 3.12 64-bit for Windows (win32) is required. Install it or pass -PythonExe <path-to-python.exe>."
}

function Invoke-BasePython {
    param([string[]]$Arguments)
    $allArgs = @()
    if ($PythonPrefixArgs.Count -gt 0) { $allArgs += $PythonPrefixArgs }
    $allArgs += $Arguments
    & $PythonExeResolved @allArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Base Python command failed (exit $LASTEXITCODE): $PythonExeResolved $($allArgs -join ' ')"
    }
}

function Invoke-VenvPython {
    param([string]$VenvPythonExe, [string[]]$Arguments)
    & $VenvPythonExe @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Venv Python command failed (exit $LASTEXITCODE): $VenvPythonExe $($Arguments -join ' ')"
    }
}

Push-Location $RepoRoot
try {
    $VenvDir = Join-Path $ScriptDir ".venv"
    $VenvPython = Join-Path $VenvDir "Scripts\python.exe"
    if ($Clean -and (Test-Path -LiteralPath $VenvDir)) {
        Remove-Item -LiteralPath $VenvDir -Recurse -Force
    }
    if (-not (Test-Path -LiteralPath $VenvPython -PathType Leaf)) {
        if (Test-Path -LiteralPath $VenvDir) {
            Remove-Item -LiteralPath $VenvDir -Recurse -Force
        }
        Write-Host "Creating isolated build virtualenv: $VenvDir"
        Invoke-BasePython -Arguments @("-m", "venv", $VenvDir)
    }

    Write-Host "Installing locked worker/build dependencies from requirements-worker.lock"
    Invoke-VenvPython -VenvPythonExe $VenvPython -Arguments @(
        "-m", "pip", "install",
        "--disable-pip-version-check",
        "--no-input",
        "--only-binary=:all:",
        "--require-hashes",
        "-r", $LockFile
    )

    $BuildDir = Join-Path $ScriptDir ".build"
    if (Test-Path -LiteralPath $BuildDir) {
        Remove-Item -LiteralPath $BuildDir -Recurse -Force
    }
    $DistDir = Join-Path $BuildDir "dist"
    $WorkDir = Join-Path $BuildDir "work"
    $LicenseDir = Join-Path $BuildDir "licenses"
    $ToolsDir = Join-Path $BuildDir "tools"
    New-Item -ItemType Directory -Path $BuildDir -Force | Out-Null
    New-Item -ItemType Directory -Path $ToolsDir -Force | Out-Null

    $ffmpegExe = (& $VenvPython -c "from importlib.metadata import distribution; import sys; wheel = distribution('imageio-ffmpeg'); exe, = [wheel.locate_file(f) for f in wheel.files if f.match('imageio_ffmpeg/binaries/ffmpeg-*.exe')]; sys.stdout.write(str(exe))").Trim()
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($ffmpegExe) -or -not (Test-Path -LiteralPath $ffmpegExe -PathType Leaf)) {
        throw "Could not locate the bundled FFmpeg executable from imageio-ffmpeg: $ffmpegExe"
    }
    $StagedFfmpeg = Join-Path $ToolsDir "ffmpeg.exe"
    Copy-Item -LiteralPath $ffmpegExe -Destination $StagedFfmpeg -Force

    $denoExe = (& $VenvPython -c "from deno import find_deno_bin; import sys; sys.stdout.write(str(find_deno_bin()))").Trim()
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($denoExe) -or -not (Test-Path -LiteralPath $denoExe -PathType Leaf)) {
        throw "Could not locate the local Deno JS runtime executable: $denoExe"
    }
    $StagedDeno = Join-Path $ToolsDir "deno.exe"
    Copy-Item -LiteralPath $denoExe -Destination $StagedDeno -Force

    Write-Host "Collecting third-party license files"
    Invoke-VenvPython -VenvPythonExe $VenvPython -Arguments @(
        $CollectLicenses,
        "--output", $LicenseDir,
        "--project-license", (Join-Path $RepoRoot "LICENSE")
    )
    if (-not (Test-Path -LiteralPath (Join-Path $LicenseDir "THIRD_PARTY_NOTICES.txt") -PathType Leaf)) {
        throw "License collection did not produce THIRD_PARTY_NOTICES.txt"
    }

    $env:MORA_REPO_ROOT = $RepoRoot
    $env:MORA_FFMPEG_EXE = $StagedFfmpeg
    $env:MORA_DENO_EXE = $StagedDeno

    # Host uses CREATE_NO_WINDOW with redirected pipes, embedded X utf8 mode, and
    # bundles yt-dlp + yt-dlp-ejs + local deno.exe without remote components.
    Write-Host "Running PyInstaller onedir build (hidden console, UTF-8 mode)"
    Invoke-VenvPython -VenvPythonExe $VenvPython -Arguments @(
        "-m", "PyInstaller",
        "--noconfirm",
        "--clean",
        "--distpath", $DistDir,
        "--workpath", $WorkDir,
        "--log-level", "INFO",
        $SpecFile
    )

    $StageBundle = Join-Path $DistDir "mora-worker"
    $StageExe = Join-Path $StageBundle "mora-worker.exe"
    if (-not (Test-Path -LiteralPath $StageExe -PathType Leaf)) {
        throw "PyInstaller did not produce expected executable: $StageExe"
    }

    $DestDir = Join-Path $RepoRoot "src-tauri\worker"
    if (Test-Path -LiteralPath $DestDir) {
        Remove-Item -LiteralPath $DestDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $DestDir -Force | Out-Null
    Get-ChildItem -LiteralPath $StageBundle -Force | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $DestDir -Recurse -Force
    }
    Copy-Item -LiteralPath $LicenseDir -Destination (Join-Path $DestDir "licenses") -Recurse -Force

    $FinalExe = Join-Path $DestDir "mora-worker.exe"
    if (-not (Test-Path -LiteralPath $FinalExe -PathType Leaf)) {
        throw "Final worker executable missing: $FinalExe"
    }

    $bundleBytes = (Get-ChildItem -LiteralPath $DestDir -Recurse -File | Measure-Object -Property Length -Sum).Sum
    Write-Host ("Built {0} ({1:N1} MiB bundle)" -f $FinalExe, ($bundleBytes / 1MB))

    if ($SelfTestWav) {
        if (-not (Test-Path -LiteralPath $SelfTestWav -PathType Leaf)) {
            throw "Self-test WAV not found: $SelfTestWav"
        }
        $outJson = Join-Path $BuildDir "self-test.stdout.json"
        $errLog = Join-Path $BuildDir "self-test.stderr.log"
        $proc = Start-Process -FilePath $FinalExe `
            -ArgumentList @("self-test", "--wav", ('"' + $SelfTestWav + '"')) `
            -NoNewWindow -Wait -PassThru `
            -RedirectStandardOutput $outJson -RedirectStandardError $errLog
        if ($proc.ExitCode -ne 0) {
            $stderrText = ""
            if (Test-Path -LiteralPath $errLog) {
                $stderrText = Get-Content -LiteralPath $errLog -Raw -Encoding UTF8
            }
            throw "mora-worker.exe self-test failed (exit $($proc.ExitCode)): $stderrText"
        }
        $parsed = Get-Content -LiteralPath $outJson -Raw -Encoding UTF8 | ConvertFrom-Json
        if (-not $parsed.text -or [int]$parsed.word_count -lt 1) {
            throw "mora-worker.exe self-test returned no transcript: $($parsed | ConvertTo-Json -Compress)"
        }
        Write-Host ("Self-test OK: word_count={0} transcribe_ms={1} text={2}" -f $parsed.word_count, $parsed.transcribe_ms, $parsed.text)
    }
}
finally {
    Pop-Location
}
