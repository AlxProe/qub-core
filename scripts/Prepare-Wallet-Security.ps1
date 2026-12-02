#Requires -Version 5.1
[CmdletBinding()]
param([switch]$InventoryOnly)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:QubLogPath=$null
$root=Split-Path -Parent $PSScriptRoot
$stamp=(Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0,8)
$reports=Join-Path $root ('security-reports\prepare-' + $stamp)
$null=New-Item -ItemType Directory -Force -Path $reports
$script:QubLogPath=Join-Path $reports 'prepare.log'
$result=[ordered]@{status='PREPARATION_FAILED';version='1.8.9';revision='r6';scope='Windows build prerequisites and synthetic fixtures';phase='initializing';installations=@();windows_gui_accepted=$false;trusted_signing_ready=$false;production_authorized=$false}
$started=Get-Date
$exitCode=1
$startChecks=$false
. (Join-Path $PSScriptRoot 'Security-Environment.ps1')
try {
    Assert-QubTestMachine
    Set-Location $root
    Assert-QubManifest $root
    $policy=Get-Content -LiteralPath (Join-Path $PSScriptRoot 'security-prerequisites.json') -Raw | ConvertFrom-Json
    $paths=Get-QubPaths
    $result.phase='inventory'
    $inventory=Get-QubInventory $paths $policy.rust_toolchain $root
    $inventory | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $reports 'inventory-before.json') -Encoding UTF8
    Show-QubInventory $inventory
    if ($InventoryOnly) {
        $result.status='INVENTORY_ONLY'; $exitCode=0
    } else {
        if ($inventory.rust_diagnostic) { throw ('Existing Rustup cannot be used: ' + $inventory.rust_diagnostic) }
        $low=@($inventory.disks | Where-Object { $_.free_gib -lt $_.minimum_gib })
        if ($low.Count -gt 0) { throw ('Insufficient free space on ' + (($low | ForEach-Object { $_.drive }) -join ', ') + '. Free space and rerun the same CMD; do not delete wallet or chain folders.') }
        if ($inventory.pending_restart.Count -gt 0 -or @($inventory.vs_instances | Where-Object { $_.PSObject.Properties['isRebootRequired'] -and $_.isRebootRequired }).Count -gt 0) {
            $result.status='PREPARATION_RESTART_REQUIRED'; $exitCode=3010
            Write-QubLog 'Windows/Visual Studio has a pending restart. Restart this mini PC yourself, then run 00-Prepare-and-Check.cmd again.'
        } else {
            $downloadDir=Join-Path $paths.cache 'downloads'
            $null=New-Item -ItemType Directory -Force -Path $downloadDir
            if (-not $inventory.vc -or -not $inventory.sdk) {
                $result.phase='microsoft-tools-install'
                $existing=@($inventory.vs_instances | Where-Object { $_.isComplete -and $_.isLaunchable } | Sort-Object { [version]$_.installationVersion } -Descending | Select-Object -First 1)
                if ($existing.Count -gt 0) {
                    $vs=$existing[0]
                    $installer=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\setup.exe'
                    $installerArgs=@('modify','--installPath',[string]$vs.installationPath,'--channelId',[string]$vs.channelId,'--passive','--norestart','--addProductLang','en-US')
                } else {
                    $installer=Join-Path $downloadDir 'vs_buildtools.exe'
                    Get-QubDownload $policy.visual_studio_bootstrapper $installer
                    $installerArgs=@('--wait','--passive','--norestart','--addProductLang','en-US')
                }
                foreach ($id in $policy.vs_components) { $installerArgs+=@('--add',[string]$id) }
                $vsExit=Invoke-QubMicrosoftInstaller $installer $installerArgs
                $result.installations+=@([pscustomobject]@{name='Microsoft C++ build tools / Windows SDK';exit_code=$vsExit})
                if ($vsExit -eq 3010 -or $vsExit -eq 1641) {
                    $result.status='PREPARATION_RESTART_REQUIRED'; $exitCode=3010
                    Write-QubLog 'Microsoft installation requires a restart. No tests will run. Restart this mini PC yourself and rerun the same CMD.'
                } elseif ($vsExit -ne 0) {
                    throw ('Microsoft installer failed with exit ' + $vsExit + '. For 1602/5004 the installation was cancelled; 1001/1618 means another installer is running. No Core tests ran.')
                } elseif (-not (Find-QubVc @(Get-QubVsInstances)) -or -not (Find-QubSdk)) {
                    throw 'Microsoft installer returned success but the C++ tools/SDK are still incomplete. Stopped before running Rustup.'
                }
            }
            if ($exitCode -ne 3010) {
                $result.phase='rust-install'
                $env:CARGO_HOME=$paths.cargo_home
                $env:RUSTUP_HOME=$paths.rustup_home
                $env:RUSTUP_DIST_SERVER='https://static.rust-lang.org'
                $env:RUSTUP_UPDATE_ROOT='https://static.rust-lang.org/rustup'
                $rustup=Find-QubRustup $paths
                if (-not $rustup) {
                    $rustInstaller=Join-Path $downloadDir ('rustup-init-' + $policy.rustup_version + '.exe')
                    Get-QubDownload $policy.rustup_url $rustInstaller
                    if ((Get-FileHash -LiteralPath $rustInstaller -Algorithm SHA256).Hash -ine $policy.rustup_sha256) { throw 'Rustup checksum mismatch; installer was not executed.' }
                    Write-QubLog 'Official Rustup checksum verified. Installing Rust/Cargo for this user with the standard Rustup user-PATH setup.'
                    Invoke-QubNative $rustInstaller @('-y','--default-host','x86_64-pc-windows-msvc','--default-toolchain',[string]$policy.rust_toolchain,'--profile','minimal')
                    $result.installations+=@([pscustomobject]@{name='Rustup';version=$policy.rustup_version;sha256=$policy.rustup_sha256})
                    $rustup=Find-QubRustup $paths
                    if (-not $rustup) { throw 'Rustup installer completed but rustup.exe was not found.' }
                }
                $currentList=Invoke-QubNative $rustup @('toolchain','list') -Capture
                $pinnedInstalled=@($currentList -split "`n" | Where-Object { ($_ -split '\s+')[0] -eq $policy.rust_toolchain }).Count -gt 0
                if (-not $pinnedInstalled) {
                    Invoke-QubNative $rustup @('toolchain','install',[string]$policy.rust_toolchain,'--profile','minimal','--no-self-update')
                    $result.installations+=@([pscustomobject]@{name='Rust compiler / Cargo';toolchain=$policy.rust_toolchain})
                }
                $result.phase='verification'
                $after=Get-QubInventory $paths $policy.rust_toolchain $root
                $after | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $reports 'inventory-after.json') -Encoding UTF8
                Show-QubInventory $after
                if ($after.pending_restart.Count -gt 0 -or @($after.vs_instances | Where-Object { $_.PSObject.Properties['isRebootRequired'] -and $_.isRebootRequired }).Count -gt 0) {
                    $result.status='PREPARATION_RESTART_REQUIRED'; $exitCode=3010
                    Write-QubLog 'A restart is pending after installation. Restart this mini PC yourself and rerun 00-Prepare-and-Check.cmd.'
                } elseif ($after.missing.Count -gt 0) {
                    throw ('Prerequisites are still incomplete: ' + ($after.missing -join '; '))
                } else {
                    Initialize-QubBuildEnvironment $after $paths $policy.rust_toolchain
                    $result.status='PREPARATION_READY'; $exitCode=0; $startChecks=$true
                }
            }
        }
    }
} catch {
    $result.error=$_.Exception.Message
    $result.error_position=$_.InvocationInfo.PositionMessage
    Write-QubLog ('ERROR: ' + $result.error)
} finally {
    $result.elapsed_seconds=[int]((Get-Date)-$started).TotalSeconds
    Save-QubReport $result $reports $root 'QUB-SECURITY-PREPARE-' $stamp
}
if ($startChecks) {
    Write-Host 'Prerequisites ready. Starting synthetic offline checks automatically...' -ForegroundColor Green
    $powershell=Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    & $powershell -NoLogo -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'Test-Wallet-Security.ps1')
    exit $LASTEXITCODE
}
exit $exitCode
