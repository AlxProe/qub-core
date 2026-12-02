param(
    [Parameter(Mandatory=$true)][string[]]$Files,
    [string]$PolicyPath = (Join-Path $PSScriptRoot '..\release\windows-signing-policy.json'),
    [string]$ReportPath = '',
    [ValidateSet('QUB Core','QUB Core Testnet')][string]$ExpectedProduct = 'QUB Core',
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')][string]$ExpectedVersion = '1.8.9',
    [switch]$SignLocal,
    [string]$CertificateThumbprint = '',
    [string]$SignToolPath = '',
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Authenticode verification requires Windows.' }
$policy = Get-Content -LiteralPath $PolicyPath -Raw | ConvertFrom-Json
if ($policy.schema -ne 1 -or $policy.enforce_signed_updates -ne $true -or @($policy.allowed_certificates).Count -eq 0) {
    throw 'SIGNING BLOCKED: no approved production certificate policy. Obtain provider approval, verify its public certificate and rebuild with approved pins first. No file was signed.'
}
foreach ($pin in $policy.allowed_certificates) {
    if ($pin.sha256 -notmatch '^[0-9a-fA-F]{64}$' -or [string]::IsNullOrWhiteSpace($pin.subject)) { throw 'Invalid certificate pin.' }
}
if (-not $SignToolPath) {
    $tool = Get-Command signtool.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($tool) { $SignToolPath = $tool.Source }
}
if (-not $SignToolPath -or -not (Test-Path -LiteralPath $SignToolPath -PathType Leaf)) { throw 'Provide -SignToolPath for the Microsoft Windows SDK signtool.exe.' }
function Certificate-Sha256($certificate) {
    $algorithm = [Security.Cryptography.SHA256]::Create()
    try { return ([BitConverter]::ToString($algorithm.ComputeHash($certificate.RawData))).Replace('-','').ToLowerInvariant() }
    finally { $algorithm.Dispose() }
}
function Assert-Pinned($certificate) {
    if ($null -eq $certificate) { throw 'Signer certificate missing.' }
    $digest = Certificate-Sha256 $certificate
    $match = @($policy.allowed_certificates | Where-Object { $_.sha256 -ieq $digest -and $_.subject -ceq $certificate.Subject })
    if ($match.Count -ne 1) { throw 'Certificate does not exactly match the approved publisher policy.' }
    return $digest
}
$targets = @()
foreach ($file in $Files) {
    $item = Get-Item -LiteralPath $file
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Signing targets must be ordinary files.' }
    if ($item.Extension -notin @('.exe','.dll')) { throw 'Only PE executable/library files are accepted.' }
    if ($item.VersionInfo.ProductName -cne $ExpectedProduct -or $item.VersionInfo.ProductVersion -cne $ExpectedVersion) { throw 'PE product/version identity differs from the approved QUB Core build.' }
    $targets += $item.FullName
}
if ($targets.Count -eq 0) { throw 'No signing targets provided.' }
if ($SignLocal) {
    if ($CertificateThumbprint -notmatch '^[0-9a-fA-F]{40}$') { throw 'An exact SHA-1 store selector is required; automatic certificate selection is disabled.' }
    $certificate = Get-Item -LiteralPath ("Cert:\CurrentUser\My\" + $CertificateThumbprint)
    $null = Assert-Pinned $certificate
    if (-not $certificate.HasPrivateKey) { throw 'No provider-backed private key is available in this certificate store.' }
    if (@($certificate.EnhancedKeyUsageList | Where-Object { $_.ObjectId.Value -eq '1.3.6.1.5.5.7.3.3' }).Count -eq 0) { throw 'Certificate lacks the code-signing purpose.' }
    if ($certificate.NotAfter -le (Get-Date) -or $certificate.NotBefore -gt (Get-Date)) { throw 'Certificate is not currently valid.' }
    foreach ($target in $targets) {
        & $SignToolPath sign /sha1 $CertificateThumbprint /s My /fd SHA256 /tr $TimestampUrl /td SHA256 $target
        if ($LASTEXITCODE -ne 0) { throw "SignTool failed; do not distribute any files from this incomplete batch." }
    }
}
$rows = @()
foreach ($target in $targets) {
    & $SignToolPath verify /pa /all /v $target
    if ($LASTEXITCODE -ne 0) { throw 'SignTool trust verification failed.' }
    $signature = Get-AuthenticodeSignature -LiteralPath $target
    if ($signature.Status -ne 'Valid') { throw 'Windows rejected the signature or certificate chain.' }
    if ($null -eq $signature.TimeStamperCertificate) { throw 'A trusted timestamp is required.' }
    $digest = Assert-Pinned $signature.SignerCertificate
    $item = Get-Item -LiteralPath $target
    $rows += [ordered]@{
        file=$item.FullName; bytes=$item.Length
        sha256=(Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant()
        product_name=$item.VersionInfo.ProductName
        product_version=$item.VersionInfo.ProductVersion
        certificate_sha256=$digest; publisher=$signature.SignerCertificate.Subject
        timestamp_publisher=$signature.TimeStamperCertificate.Subject
    }
}
$report = [ordered]@{status='PASS_SIGNATURES_ONLY'; utc=(Get-Date).ToUniversalTime().ToString('o'); policy_sha256=(Get-FileHash -LiteralPath $PolicyPath -Algorithm SHA256).Hash.ToLowerInvariant(); artifacts=$rows}
if ($ReportPath) {
    if (Test-Path -LiteralPath $ReportPath) { throw 'Report already exists; choose a fresh report filename.' }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReportPath -Encoding UTF8
}
$report | ConvertTo-Json -Depth 8
Write-Host 'Signatures verified. Build provenance, functional acceptance, installer contents and deployment approval remain separate gates.'
