param(
    [string]$Directory = "",
    [string[]]$Files = @(),
    [string]$ReportPath = "",
    [bool]$RequireTimestamp = $true
)

$ErrorActionPreference = "Stop"

function Get-CertificateSha256([System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate) {
    [System.Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($Certificate.RawData))
}

# Embedded Authenticode digest algorithm OIDs (outer signer and nested signers).
function Get-AuthenticodeDigests([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $optional = [BitConverter]::ToInt32($bytes, 0x3c) + 24
    $directories = $optional + $(if ([BitConverter]::ToUInt16($bytes, $optional) -eq 0x20b) { 112 } else { 96 })
    $offset = [BitConverter]::ToInt32($bytes, $directories + 32)
    $size = [BitConverter]::ToInt32($bytes, $directories + 36)
    if ($offset -le 0 -or $size -le 8 -or [int64]$offset + $size -gt $bytes.Length) {
        throw "No embedded signature: $Path"
    }
    $length = [BitConverter]::ToInt32($bytes, $offset)
    if ($length -le 8 -or $length -gt $size) { throw "Malformed certificate table: $Path" }
    $pkcs7 = [byte[]]::new($length - 8)
    [Array]::Copy($bytes, $offset + 8, $pkcs7, 0, $pkcs7.Length)
    $pending = [System.Collections.Generic.Queue[byte[]]]::new()
    $pending.Enqueue($pkcs7)
    while ($pending.Count -gt 0) {
        $cms = [System.Security.Cryptography.Pkcs.SignedCms]::new()
        $cms.Decode($pending.Dequeue())
        foreach ($signerInfo in $cms.SignerInfos) {
            $signerInfo.DigestAlgorithm.Value
            foreach ($attribute in $signerInfo.UnsignedAttributes) {
                if ($attribute.Oid.Value -ne "1.3.6.1.4.1.311.2.4.1") { continue }
                foreach ($value in $attribute.Values) { $pending.Enqueue($value.RawData) }
            }
        }
    }
}

# SHA-256, SHA-384 and SHA-512 only; SHA-1 and MD5 are refused.
$allowedDigests = @("2.16.840.1.101.3.4.2.1", "2.16.840.1.101.3.4.2.2", "2.16.840.1.101.3.4.2.3")

$targets = [System.Collections.Generic.List[System.IO.FileInfo]]::new()
if ($Directory -ne "") {
    if (-not (Test-Path -LiteralPath $Directory)) {
        throw "Verification directory does not exist: $Directory"
    }
    foreach ($item in @(Get-ChildItem -LiteralPath $Directory -File -Filter "*.exe" | Sort-Object Name)) {
        $targets.Add($item)
    }
}
foreach ($path in $Files) {
    if ([string]::IsNullOrWhiteSpace($path)) { continue }
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Expected signed file does not exist: $path"
    }
    $targets.Add((Get-Item -LiteralPath $path))
}
if ($targets.Count -eq 0) {
    throw "No executable files were provided for Authenticode verification."
}

foreach ($file in $targets) {
    Write-Output "Checking Authenticode: $($file.FullName)"
    $verified = Get-AuthenticodeSignature -LiteralPath $file.FullName
    if ($null -eq $verified.SignerCertificate) {
        throw "Missing Authenticode signature: $($file.Name)"
    }
    $signer = $verified.SignerCertificate
    if ($signer.Subject -eq $signer.Issuer) {
        throw "Self-signed certificate is not permitted: $($file.Name)"
    }
    if ($verified.Status -ne "Valid") {
        throw "Invalid Authenticode signature on $($file.Name): $($verified.Status) ($($verified.StatusMessage))"
    }
    $timestamped = $null -ne $verified.TimeStamperCertificate
    if ($RequireTimestamp -and -not $timestamped) {
        throw "Missing Authenticode timestamp signature: $($file.Name)"
    }
    $digests = @(Get-AuthenticodeDigests $file.FullName)
    if ($digests.Count -eq 0) {
        throw "No signer info in embedded PKCS #7 signature: $($file.Name)"
    }
    $refused = @($digests | Where-Object { $_ -notin $allowedDigests })
    if ($refused.Count -gt 0) {
        throw "Signature digest $($refused -join ', ') is not SHA-2: $($file.Name)"
    }
    $signerSha256 = Get-CertificateSha256 $signer
    if ($ReportPath -ne "") {
        $reportDir = Split-Path -Parent $ReportPath
        if ($reportDir -and -not (Test-Path -LiteralPath $reportDir)) {
            New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
        }
        $report = @()
        if (Test-Path -LiteralPath $ReportPath) {
            $report = @(Get-Content -LiteralPath $ReportPath -Raw | ConvertFrom-Json)
        }
        $report += [pscustomobject]@{
            file = $file.Name
            status = [string]$verified.Status
            sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
            subject = $signer.Subject
            issuer = $signer.Issuer
            certificateSha256 = $signerSha256
            digests = $digests
            timestamped = $timestamped
        }
        ConvertTo-Json -InputObject @($report) -Depth 4 | Set-Content -LiteralPath $ReportPath -Encoding utf8
    }
    Write-Output "$($file.Name): Valid; certificate SHA-256 $signerSha256; digests $($digests -join ', '); timestamped=$timestamped"
}
