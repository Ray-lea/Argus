#Requires -Version 7.2
<#
.SYNOPSIS
    Publish read-only aibook 15 sensor samples for Argus. Ctrl+C to stop.
.PARAMETER TuningRoot
    Root of the user's thunderobot-aibook15-tuning checkout.
#>
[CmdletBinding()]
param(
    [string]$TuningRoot,
    [switch]$Once
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$machine = Get-ItemProperty -LiteralPath 'HKLM:\HARDWARE\DESCRIPTION\System\BIOS'
if ($machine.SystemManufacturer -ne 'ThundeRobot' -or $machine.SystemSKU -ne 'aibook 15-MTL' -or
    $machine.BIOSVersion -ne 'R07BB09') {
    throw '仅支持 ThundeRobot aibook 15-MTL，BIOS R07BB09。'
}

if (-not $TuningRoot) {
    Add-Type -AssemblyName System.Windows.Forms
    $dialog = [System.Windows.Forms.FolderBrowserDialog]::new()
    try {
        $dialog.Description = '请选择雷神调优项目的根目录（包含「核心脚本」的文件夹）'
        $dialog.UseDescriptionForTitle = $true
        $dialog.ShowNewFolderButton = $false
        if ($dialog.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) { return }
        $TuningRoot = $dialog.SelectedPath
    } finally {
        $dialog.Dispose()
    }
}
$core = Join-Path (Resolve-Path -LiteralPath $TuningRoot).Path '核心脚本'
$reader = Join-Path $core '雷神风扇曲线控制_v2.ps1'
if (-not (Test-Path -LiteralPath $reader -PathType Leaf)) {
    throw '找不到风扇脚本。请选择包含「核心脚本」的调优项目根目录。'
}
# Pin the reviewed upstream script, allowing Git's CRLF conversion and UTF-8 BOM.
$source = [IO.File]::ReadAllText($reader).Replace("`r`n", "`n").TrimEnd()
$hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($source)))
if ($hash -ne 'D7E824D8E27CECFC171B1733878A4021D45B2305E8F006B2FD3D814E726137CA') {
    throw '风扇脚本校验失败。请使用 thunderobot-aibook15-tuning 的 603445898fd1462f6363441882db9e5a1e2b0e94 版本。'
}

# Dot-source the checked text, not a second read of the path. Upstream skips its
# command dispatcher when dot-sourced. Never start a service or change a profile.
. ([scriptblock]::Create($source)) -ProfilePath (Join-Path $core 'fan_profiles.json') -BackupPath (Join-Path $core 'ec_curve_v2_backup.json')

function Get-AibookPolicy {
    try {
        $state = [IO.File]::ReadAllText((Join-Path $core 'daemon_state.json')) | ConvertFrom-Json
        $updated = [datetime]::ParseExact($state.updated_at, 'yyyy-MM-dd HH:mm:ss', [cultureinfo]::InvariantCulture)
        $age = ([datetime]::Now - $updated).TotalSeconds
        # Match the Rust reader's ASCII policy names, including DC_H-EARtH.
        if ($age -ge 0 -and $age -lt 25 -and $state.mode -is [string] -and
            $state.mode -cmatch '\A[A-Za-z0-9_-]{1,48}\z') {
            return $state.mode
        }
        return $null
    } catch { return $null }
}

$folder = Join-Path $env:USERPROFILE '.argus-aibook'
[void][IO.Directory]::CreateDirectory($folder)
$target = Join-Path $folder 'telemetry.json'
$temp = Join-Path $folder "sample-$PID.tmp"
try {
    $writer = [IO.File]::Open((Join-Path $folder 'writer.lock'), 'OpenOrCreate', 'Write', 'None')
} catch [IO.IOException] {
    throw '无法锁定采集文件。请检查是否已经有一个采集窗口在运行。'
}
try {
    if (-not $Once) { Write-Host '正在向 Argus 提供只读 EC 数据。按 Ctrl+C 停止。' }
    do {
        $ec = Get-EcFanStatus
        $sample = [ordered]@{
            schema = 1
            timestampMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            rpm = @($ec.Fan1RPM, $ec.Fan2RPM)
            targetRpm = @($ec.TargetF1, $ec.TargetF2)
            celsius = @($ec.CPUT_S0, $ec.CPUS_S1, $ec.WLAS_S2, $ec.CHIS_S3)
            level = $ec.ActiveLevel
            mode = $ec.ModeCode
            policy = Get-AibookPolicy
        } | ConvertTo-Json -Compress
        [IO.File]::WriteAllText($temp, $sample)
        [IO.File]::Move($temp, $target, $true)
        if ($Once) { $sample; break }
        Start-Sleep -Seconds 2
    } while ($true)
} finally {
    $writer.Dispose()
    [IO.File]::Delete($temp)
}
