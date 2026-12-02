#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:QubLogPath=$null
$root=Split-Path -Parent $PSScriptRoot
$stamp=(Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss')+'-'+[Guid]::NewGuid().ToString('N').Substring(0,8)
$reports=Join-Path $root ('security-reports\branding-'+$stamp)
$null=New-Item -ItemType Directory -Force -Path $reports
$script:QubLogPath=Join-Path $reports 'branding-check.log'
$result=[ordered]@{status='FAILED';version='1.8.9';revision='r6';phase='preflight';scope='Native build and QUB Core executable identity checks; no GUI or installer execution';gui_panel_r4_accepted=$true;windows_gui_accepted=$false;installer_upgrade_accepted=$false;trusted_signing_ready=$false;production_authorized=$false;steps=@();executables=@()}
$exitCode=1
$started=Get-Date
. (Join-Path $PSScriptRoot 'Security-Environment.ps1')
function Run-QubBrandCargo([string[]]$Arguments) {
    Write-QubLog ('cargo '+($Arguments -join ' '))
    Invoke-QubNative 'cargo.exe' $Arguments
    $script:result.steps+=('cargo '+($Arguments -join ' '))
}
function Assert-QubBrandSource {
    $gui=Get-Content -Raw -LiteralPath (Join-Path $root 'src\bin\qub_core.rs')
    if ($gui -notmatch 'const APP_TITLE: &str = "QUB Core";' -or $gui -notmatch 'const APP_TITLE_TESTNET: &str = "QUB Core Testnet";') { throw 'Unexpected GUI branding.' }
    if ($gui -match 'HF133 (ready|active)' -or $gui -match 'self\.opening_banner') { throw 'An old title badge or baked-in splash banner is still active.' }
    $installer=Get-Content -Raw -LiteralPath (Join-Path $root 'installer\QUB-Core.iss')
    foreach ($required in @('8E24D6B6-51BE-4C5C-9C01-0B3F3A000100','2D0E5C31-5E3E-4B1C-9C9C-0B3F3A000110','UsePreviousAppDir=yes','VersionInfoProductName={#MyAppName}')) {
        if (-not $installer.Contains($required)) { throw ('Installer compatibility contract missing: '+$required) }
    }
    $logo=Join-Path $root 'assets\qubit-coin-logo.png'
    if (-not (Test-Path -LiteralPath $logo -PathType Leaf)) { throw 'Official QUB logo missing; Windows resource metadata cannot be verified.' }
    $script:result.logo_sha256=(Get-FileHash -LiteralPath $logo -Algorithm SHA256).Hash.ToLowerInvariant()
}
try {
    Assert-QubTestMachine
    Set-Location $root
    Assert-QubManifest $root
    Assert-QubBrandSource
    $result.source_manifest_sha256=(Get-FileHash -LiteralPath (Join-Path $root 'SECURITY-SOURCE-MANIFEST.json') -Algorithm SHA256).Hash.ToLowerInvariant()
    $policy=Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'security-prerequisites.json') | ConvertFrom-Json
    $paths=Get-QubPaths
    $inventory=Get-QubInventory $paths $policy.rust_toolchain $root
    Show-QubInventory $inventory
    if ($inventory.missing.Count -gt 0) { throw ('Build prerequisites missing: '+($inventory.missing -join '; ')+'. Run 00-Prepare-and-Check.cmd.') }
    if ($inventory.pending_restart.Count -gt 0 -or @($inventory.vs_instances | Where-Object { $_.PSObject.Properties['isRebootRequired'] -and $_.isRebootRequired }).Count -gt 0) { throw 'Restart the testing mini PC to complete its pending Windows/Visual Studio update first.' }
    if (@($inventory.disks | Where-Object { $_.free_gib -lt 8 }).Count -gt 0) { throw 'At least 8 GiB free is required for build outputs.' }
    Initialize-QubBuildEnvironment $inventory $paths $policy.rust_toolchain
    $target='x86_64-pc-windows-msvc'
    $updater=Join-Path $root 'tools\updater-evidence\Cargo.toml'
    $result.phase='dependencies'
    Run-QubBrandCargo @('fetch','--locked','--target',$target)
    Run-QubBrandCargo @('fetch','--locked','--target',$target,'--manifest-path',$updater)
    $result.phase='native-build'
    Run-QubBrandCargo @('build','--locked','--offline','--target',$target,'--bins')
    $result.phase='updater-identity-tests'
    Run-QubBrandCargo @('test','--locked','--offline','--target',$target,'--manifest-path',$updater,'--','--test-threads=1')
    Run-QubBrandCargo @('test','--locked','--offline','--target',$target,'--manifest-path',$updater,'--features','fixture-pinned','--','--test-threads=1')
    $result.phase='windows-resource-metadata'
    foreach ($name in @('qub-core.exe','qubd.exe','qub-rpc-miner.exe')) {
        $file=Join-Path $paths.target ($target+'\debug\'+$name)
        $item=Get-Item -LiteralPath $file
        $info=$item.VersionInfo
        if ($info.ProductName -cne 'QUB Core' -or $info.FileDescription -cne 'QUB Core' -or $info.ProductVersion -cne '1.8.9') {
            throw ('Windows product metadata mismatch: '+$name)
        }
        $result.executables+=[ordered]@{file=$name;bytes=$item.Length;sha256=(Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant();product_name=$info.ProductName;description=$info.FileDescription;product_version=$info.ProductVersion}
        Write-QubLog ('Verified Windows metadata: '+$name+' / '+$info.ProductName+' / '+$info.ProductVersion)
    }
    $result.phase='complete';$result.status='PASS_BRANDING_BUILD_ONLY';$exitCode=0
} catch {
    $result.error=$_.Exception.Message
    $result.error_position=$_.InvocationInfo.PositionMessage
    Write-QubLog ('ERROR: '+$result.error)
} finally {
    $result.elapsed_seconds=[int]((Get-Date)-$started).TotalSeconds
    Save-QubReport $result $reports $root 'QUB-BRANDING-' $stamp
    Write-Host 'No Core GUI, node, miner, installer or production wallet was opened.'
    Write-Host 'This is a private debug build check. Installer upgrade, full GUI integration and trusted signing remain separate.'
}
exit $exitCode
