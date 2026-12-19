#Requires -Version 7.2
# Exercise Windows sharing violations without starting the collector or accessing the EC.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { return }
$scriptPath = Join-Path $PSScriptRoot 'Watch-Aibook.ps1'
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$null, [ref]$errors)
if ($errors) { throw ($errors -join [Environment]::NewLine) }
$publisher = $ast.Find({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Publish-AibookSample'
}, $false)
. ([scriptblock]::Create($publisher.Extent.Text))

$folder = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
[void][IO.Directory]::CreateDirectory($folder)
$target = Join-Path $folder 'telemetry.json'
$temp = Join-Path $folder 'sample.tmp'
try {
    [IO.File]::WriteAllText($temp, 'old')
    Publish-AibookSample $temp $target
    [IO.File]::WriteAllText($temp, 'new')

    # Deny delete sharing until the retry budget is exhausted.
    $handle = [IO.File]::OpenRead($target)
    try {
        try {
            Publish-AibookSample $temp $target
            throw 'Publishing over a locked sample succeeded'
        } catch [IO.IOException], [UnauthorizedAccessException] {
            if (($_.Exception.HResult -band 0xffff) -notin 5, 32, 33) { throw }
        }
        if ([IO.File]::ReadAllText($target) -cne 'old' -or [IO.File]::ReadAllText($temp) -cne 'new') {
            throw 'A failed rename changed a sample'
        }

        # Release the same read handle while publication retries.
        $release = [powershell]::Create()
        try {
            [void]$release.AddScript('param($file) Start-Sleep -Milliseconds 80; $file.Dispose()').AddArgument($handle)
            $pending = $release.BeginInvoke()
            Publish-AibookSample $temp $target
            $release.EndInvoke($pending)
        } finally { $release.Dispose() }
    } finally { $handle.Dispose() }
    if ([IO.File]::ReadAllText($target) -cne 'new' -or [IO.File]::Exists($temp)) {
        throw 'The new sample was not published'
    }
    try {
        Publish-AibookSample $temp $target
        throw 'A missing source was ignored'
    } catch [IO.FileNotFoundException] {
        if ([IO.File]::ReadAllText($target) -cne 'new') { throw 'Lost the last complete sample' }
    }
    'aibook publication checks passed'
} finally {
    [IO.File]::Delete($temp)
    [IO.File]::Delete($target)
    [IO.Directory]::Delete($folder)
}
