#Requires -Version 5.1
# Test just the policy reader without loading the EC script or touching live data.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$scriptPath = Join-Path $PSScriptRoot 'Watch-Aibook.ps1'
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$null, [ref]$errors)
if ($errors) { throw ($errors -join [Environment]::NewLine) }
$reader = $ast.Find({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Get-AibookPolicy'
}, $false)
. ([scriptblock]::Create($reader.Extent.Text))

function Assert-Policy($Mode, $Expected, $Age = 0) {
    $state = @{
        updated_at = [datetime]::Now.AddSeconds(-$Age).ToString('yyyy-MM-dd HH:mm:ss', [cultureinfo]::InvariantCulture)
        mode = $Mode
    } | ConvertTo-Json -Compress
    [IO.File]::WriteAllText($path, $state)
    $actual = Get-AibookPolicy
    if ($Expected -cne $actual) { throw "Unexpected policy for $state" }
}

$core = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
[void][IO.Directory]::CreateDirectory($core)
$path = Join-Path $core 'daemon_state.json'
try {
    if ($null -ne (Get-AibookPolicy)) { throw 'Missing state file produced a policy' }
    Assert-Policy 'DC_H-EARtH' 'DC_H-EARtH'
    Assert-Policy 'AC_MaxPerf' 'AC_MaxPerf'
    Assert-Policy 'A' 'A'
    Assert-Policy ('A' * 48) ('A' * 48)
    Assert-Policy 'AC_MaxPerf' $null 25
    Assert-Policy 'AC_MaxPerf' $null -60
    foreach ($value in @($null, '', 123, $true, @('AC_MaxPerf'), ('A' * 49), "AC_MaxPerf$([char]10)", [string][char]0x212A)) {
        Assert-Policy $value $null
    }
    'aibook policy checks passed'
} finally {
    [IO.File]::Delete($path)
    [IO.Directory]::Delete($core)
}
