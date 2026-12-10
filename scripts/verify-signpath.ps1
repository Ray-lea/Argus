param(
    [Parameter(Mandatory = $true)][string]$Directory
)

$ErrorActionPreference = "Stop"

# Certificates are compared by SHA-256; .NET's Thumbprint is SHA-1.
function Get-CertificateSha256([System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate) {
    [System.Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($Certificate.RawData))
}

# The digest algorithm OIDs of the Authenticode signatures embedded in a PE
# file, the outer signer first, then nested ones (Get-AuthenticodeSignature
# reports neither).
function Get-AuthenticodeDigests([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $optional = [BitConverter]::ToInt32($bytes, 0x3c) + 24
    $directories = $optional + $(if ([BitConverter]::ToUInt16($bytes, $optional) -eq 0x20b) { 112 } else { 96 })
    # Data directory 4, the certificate table, holds a file offset rather than an RVA.
    $offset = [BitConverter]::ToInt32($bytes, $directories + 32)
    $size = [BitConverter]::ToInt32($bytes, $directories + 36)
    if ($offset -le 0 -or $size -le 8 -or [int64]$offset + $size -gt $bytes.Length) {
        throw "No embedded signature: $Path"
    }
    # WIN_CERTIFICATE: dwLength, wRevision, wCertificateType, then PKCS #7.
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
                # szOID_NESTED_SIGNATURE
                if ($attribute.Oid.Value -ne "1.3.6.1.4.1.311.2.4.1") { continue }
                foreach ($value in $attribute.Values) { $pending.Enqueue($value.RawData) }
            }
        }
    }
}

# SHA-256, SHA-384 and SHA-512; anything else (SHA-1, MD5) is refused.
$allowedDigests = @("2.16.840.1.101.3.4.2.1", "2.16.840.1.101.3.4.2.2", "2.16.840.1.101.3.4.2.3")

if ($env:GITHUB_ACTIONS -ne "true" -or $env:RUNNER_ENVIRONMENT -ne "github-hosted") {
    throw "Test-certificate trust is restricted to an ephemeral GitHub-hosted runner."
}

$stage = Join-Path $PSScriptRoot "..\target\signpath"
$certificatePath = Join-Path $stage "test-certificate.cer"
$reportPath = Join-Path $stage "signatures.json"
$files = @(Get-ChildItem -LiteralPath $Directory -File -Filter "*.exe")
if ($files.Count -eq 0) { throw "No signed executables were returned." }

$certificate = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($certificatePath)
$certificateSha256 = Get-CertificateSha256 $certificate
# Preflight fetched this public certificate from the selected SignPath policy.
# CurrentUser\Root can display a native confirmation dialog in unattended
# sessions. The hosted Windows runner is already an administrator.
$principal = [System.Security.Principal.WindowsPrincipal]::new([System.Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "The isolated Windows runner must already have administrator rights."
}
Write-Output "Importing the pinned test certificate on the isolated runner."
Import-Certificate -FilePath $certificatePath -CertStoreLocation Cert:\LocalMachine\Root -Confirm:$false | Out-Null
Write-Output "Test certificate imported."

foreach ($file in $files) {
    Write-Output "Checking Authenticode: $($file.Name)"
    $signature = Get-AuthenticodeSignature -LiteralPath $file.FullName
    if ($null -eq $signature.SignerCertificate) { throw "Missing signature: $($file.Name)" }
    $signer = $signature.SignerCertificate
    if ($signer.Subject -ne $signer.Issuer) {
        throw "The test workflow requires the provided self-signed test certificate."
    }
    $signerSha256 = Get-CertificateSha256 $signer
    if ($signerSha256 -ne $certificateSha256) {
        throw "Signing certificate changed between phases: $($file.Name)"
    }
    $verified = Get-AuthenticodeSignature -LiteralPath $file.FullName
    if ($verified.Status -ne "Valid") {
        throw "Invalid signature on $($file.Name): $($verified.Status)"
    }
    $digests = @(Get-AuthenticodeDigests $file.FullName)
    if ($digests.Count -eq 0) { throw "No signer in the embedded signature: $($file.Name)" }
    $refused = @($digests | Where-Object { $_ -notin $allowedDigests })
    if ($refused.Count -gt 0) {
        throw "Signature digest $($refused -join ', ') is not SHA-2: $($file.Name)"
    }
    $report = @()
    if (Test-Path -LiteralPath $reportPath) {
        $report = @(Get-Content -LiteralPath $reportPath -Raw | ConvertFrom-Json)
    }
    $report += [pscustomobject]@{
        file = $file.Name
        status = [string]$verified.Status
        sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        subject = $signer.Subject
        certificateSha256 = $signerSha256
        digests = $digests
        timestamped = $null -ne $verified.TimeStamperCertificate
    }
    $report | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath $reportPath -Encoding utf8
    Write-Output "$($file.Name): Valid; certificate SHA-256 $signerSha256; digests $($digests -join ', ')"
}
