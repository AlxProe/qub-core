#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:QubLogPath=$null
$root=Split-Path -Parent $PSScriptRoot
$stamp=(Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0,8)
$reports=Join-Path $root ('security-reports\checks-' + $stamp)
$null=New-Item -ItemType Directory -Force -Path $reports
$script:QubLogPath=Join-Path $reports 'offline-checks.log'
$result=[ordered]@{status='FAILED';scope='Synthetic offline fixtures only';version='1.8.9';revision='r6';phase='preflight';windows_gui_accepted=$false;trusted_signing_ready=$false;production_authorized=$false;steps=@()}
$started=Get-Date
$exitCode=1
. (Join-Path $PSScriptRoot 'Security-Environment.ps1')
function Run-QubCargo([string[]]$Arguments) {
    $title='cargo ' + ($Arguments -join ' ')
    Write-QubLog ("`r`n" + $title)
    Invoke-QubNative 'cargo.exe' $Arguments
    $script:result.steps+=$title
}
try {
    Assert-QubTestMachine
    Set-Location $root
    Assert-QubManifest $root
    $policy=Get-Content -LiteralPath (Join-Path $PSScriptRoot 'security-prerequisites.json') -Raw | ConvertFrom-Json
    $paths=Get-QubPaths
    $inventory=Get-QubInventory $paths $policy.rust_toolchain $root
    $inventory | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $reports 'inventory.json') -Encoding UTF8
    Show-QubInventory $inventory
    if ($inventory.missing.Count -gt 0) { throw ('Prerequisites missing: ' + ($inventory.missing -join '; ') + '. Run 00-Prepare-and-Check.cmd.') }
    if ($inventory.pending_restart.Count -gt 0 -or @($inventory.vs_instances | Where-Object { $_.PSObject.Properties['isRebootRequired'] -and $_.isRebootRequired }).Count -gt 0) { throw 'Windows/Visual Studio restart pending. Restart the mini PC and rerun 00-Prepare-and-Check.cmd.' }
    if (@($inventory.disks | Where-Object { $_.free_gib -lt [math]::Min(8,$_.minimum_gib) }).Count -gt 0) { throw 'Insufficient free space on a build/tool drive. Free space before compiling.' }
    Initialize-QubBuildEnvironment $inventory $paths $policy.rust_toolchain
    $result.steps+='All prerequisites discovered; x64 MSVC developer environment and Rust 1.100.1 verified.'
    $result.phase='compiler-sdk-smoke'
    $smoke=Join-Path $paths.cache ('smoke-' + $stamp)
    Invoke-QubToolchainSmoke $root $smoke
    $result.steps+='C / Windows SDK / resource compiler / linker / Rust executable smoke passed.'
    $target='x86_64-pc-windows-msvc'
    $result.phase='dependency-download'
    Run-QubCargo @('fetch','--locked','--target',$target)
    $updaterEvidence=Join-Path $root 'tools\updater-evidence\Cargo.toml'
    Run-QubCargo @('fetch','--locked','--target',$target,'--manifest-path',$updaterEvidence)
    $result.phase='compile-check'
    Run-QubCargo @('check','--locked','--offline','--target',$target,'--all-targets')
    $result.phase='updater-regression-tests'
    Run-QubCargo @('test','--locked','--offline','--target',$target,'--manifest-path',$updaterEvidence,'--','--test-threads=1')
    Run-QubCargo @('test','--locked','--offline','--target',$target,'--manifest-path',$updaterEvidence,'--features','fixture-pinned','--','--test-threads=1')
    $result.phase='native-wallet-tests'
    Run-QubCargo @('test','--locked','--offline','--target',$target,'--lib','wallet_','--','--test-threads=1')
    $result.phase='signature-policy-tests'
    Run-QubCargo @('test','--locked','--offline','--target',$target,'--lib','windows_signing::','--','--test-threads=1')
    $result.phase='ethereum-ui-unit-tests'
    Run-QubCargo @('test','--locked','--offline','--target',$target,'--bin','qub-core','core_wallet_security::','--','--test-threads=1')
    $result.phase='hf135-regression-tests'
    Run-QubCargo @('test','--locked','--offline','--target',$target,'--lib','hf135_','--','--test-threads=1')
    $result.phase='complete'; $result.status='PASS_OFFLINE_ONLY'; $exitCode=0
} catch {
    $result.error=$_.Exception.Message
    $result.error_position=$_.InvocationInfo.PositionMessage
    Write-QubLog ('ERROR: ' + $result.error)
    Write-QubLog 'If Windows security blocked a tool/test, keep this report. Do not disable Defender/Smart App Control or add exclusions.'
} finally {
    $result.elapsed_seconds=[int]((Get-Date)-$started).TotalSeconds
    $lock=Join-Path $root 'Cargo.lock'
    if (Test-Path -LiteralPath $lock) { $result.cargo_lock_sha256=(Get-FileHash -LiteralPath $lock -Algorithm SHA256).Hash.ToLowerInvariant() }
    Save-QubReport $result $reports $root 'QUB-WALLET-SECURITY-' $stamp
    Write-Host 'Tests did not launch the Core GUI, mine, migrate a wallet or deploy anything.'
    Write-Host 'PASS_OFFLINE_ONLY is not production acceptance; Windows GUI and certificate/provider checks remain pending.'
}
exit $exitCode
