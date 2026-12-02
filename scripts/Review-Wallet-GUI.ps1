#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:QubLogPath=$null
$root=Split-Path -Parent $PSScriptRoot
$stamp=(Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss')+'-'+[Guid]::NewGuid().ToString('N').Substring(0,8)
$reports=Join-Path $root ('security-reports\gui-'+$stamp)
$null=New-Item -ItemType Directory -Force -Path $reports
$script:QubLogPath=Join-Path $reports 'gui-review.log'
$result=[ordered]@{status='FAILED';version='1.8.9';revision='r6';phase='preflight';scope='Actual wallet-security panel with synthetic wallets and no Core startup';gui_panel_accepted=$false;windows_gui_accepted=$false;trusted_signing_ready=$false;production_authorized=$false;steps=@()}
$exitCode=1
$started=Get-Date
. (Join-Path $PSScriptRoot 'Security-Environment.ps1')
function Run-QubGuiCargo([string[]]$Arguments) {
    Write-QubLog ('cargo '+($Arguments -join ' '))
    Invoke-QubNative 'cargo.exe' $Arguments
    $script:result.steps+=('cargo '+($Arguments -join ' '))
}
function Assert-QubReviewDirectory([string]$Path) {
    $item=Get-Item -LiteralPath $Path -Force
    while ($null -ne $item) {
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Linked/reparse paths are not allowed for GUI review.' }
        $item=$item.Parent
    }
}
function Read-QubGuiPhase([string]$Session,[int]$Phase) {
    $file=Join-Path $Session ('gui-phase-'+$Phase+'.json')
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw 'The review window did not produce its receipt. Keep the report for diagnosis.' }
    $receipt=Get-Content -LiteralPath $file -Raw | ConvertFrom-Json
    if ($receipt.schema -ne 1 -or $receipt.phase -ne $Phase -or $receipt.version -ne '1.8.9' -or $receipt.full_core_gui_accepted -ne $false -or $receipt.public_signing_ready -ne $false -or $receipt.production_authorized -ne $false) { throw 'Unexpected GUI review receipt.' }
    # Allowlist the two receipts only. Never copy a session directory or wallet.
    Copy-Item -LiteralPath $file -Destination $reports
    return $receipt
}
try {
    Assert-QubTestMachine
    Set-Location $root
    Assert-QubManifest $root
    $result.source_manifest_sha256=(Get-FileHash -LiteralPath (Join-Path $root 'SECURITY-SOURCE-MANIFEST.json') -Algorithm SHA256).Hash.ToLowerInvariant()
    $policy=Get-Content -LiteralPath (Join-Path $PSScriptRoot 'security-prerequisites.json') -Raw | ConvertFrom-Json
    $paths=Get-QubPaths
    $inventory=Get-QubInventory $paths $policy.rust_toolchain $root
    Show-QubInventory $inventory
    if ($inventory.missing.Count -gt 0) { throw ('Build prerequisites missing: '+($inventory.missing -join '; ')+'. Run 00-Prepare-and-Check.cmd.') }
    if ($inventory.pending_restart.Count -gt 0 -or @($inventory.vs_instances | Where-Object { $_.PSObject.Properties['isRebootRequired'] -and $_.isRebootRequired }).Count -gt 0) { throw 'A Windows/Visual Studio restart is pending. Restart the mini PC before the GUI review.' }
    if (@($inventory.disks | Where-Object { $_.free_gib -lt 8 }).Count -gt 0) { throw 'At least 8 GiB free is required for build outputs.' }
    Initialize-QubBuildEnvironment $inventory $paths $policy.rust_toolchain
    $target='x86_64-pc-windows-msvc'
    $manifest=Join-Path $root 'tools\wallet-gui-review\Cargo.toml'
    $result.phase='dependency-download'
    Run-QubGuiCargo @('fetch','--locked','--target',$target,'--manifest-path',$manifest)
    $result.phase='review-harness-tests'
    Run-QubGuiCargo @('test','--locked','--offline','--target',$target,'--manifest-path',$manifest,'--','--test-threads=1')
    $result.phase='review-harness-build'
    Run-QubGuiCargo @('build','--locked','--offline','--target',$target,'--manifest-path',$manifest)
    $built=Join-Path $paths.target ($target+'\debug\qub-wallet-gui-review.exe')
    if (-not (Test-Path -LiteralPath $built -PathType Leaf)) { throw 'GUI review executable missing after build.' }
    $parent=Join-Path $paths.cache 'gui-sessions'
    $null=New-Item -ItemType Directory -Force -Path $parent
    Assert-QubReviewDirectory $parent
    $session=Join-Path $parent $stamp
    $null=New-Item -ItemType Directory -Path $session
    $marker=[ordered]@{schema=1;purpose='qub-synthetic-wallet-gui';source_manifest_sha256=$result.source_manifest_sha256;created_utc=(Get-Date).ToUniversalTime().ToString('o')}
    # Rust JSON accepts UTF-8 without BOM; PowerShell 5.1's default UTF8 adds one.
    $utf8=New-Object Text.UTF8Encoding($false)
    [IO.File]::WriteAllText((Join-Path $session 'QUB-WALLET-GUI-REVIEW.json'),($marker|ConvertTo-Json -Compress),$utf8)
    $exe=Join-Path $session 'qub-wallet-gui-review.exe'
    Copy-Item -LiteralPath $built -Destination $exe
    $hash=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    if ($hash -ne (Get-FileHash -LiteralPath $built -Algorithm SHA256).Hash) { throw 'Review executable copy hash mismatch.' }
    $result.review_executable_sha256=$hash.ToLowerInvariant()
    $result.fixture_directory=$session
    Write-QubLog 'Opening the isolated Wallet security panel. Follow the checklist in the window.'
    Write-QubLog 'Use only the two displayed review passphrases. Do not import keys or fund the fixture addresses.'
    Write-QubLog 'Leave this CMD open. After phase 1 it will reopen the same fixture in a new process.'
    $result.phase='gui-phase-1'
    Invoke-QubNative $exe @($session,'1')
    $first=Read-QubGuiPhase $session 1
    if ($first.status -ne 'READY_FOR_REOPEN') {
        $result.status='REVIEW_REQUIRED';$exitCode=2
        Write-QubLog 'Phase 1 was closed before all observations and visual confirmation completed.'
    } else {
        $result.phase='gui-phase-2'
        Write-QubLog 'Phase 1 completed. Reopening the fixture wallets locked in a new process.'
        Invoke-QubNative $exe @($session,'2')
        $second=Read-QubGuiPhase $session 2
        if ($second.status -eq 'GUI_PANEL_PASS' -and $second.gui_panel_complete -eq $true -and $second.visual_confirmed -eq $true) {
            $result.phase='complete';$result.status='PASS_GUI_PANEL_ONLY';$result.gui_panel_accepted=$true;$exitCode=0
        } else {
            $result.status='REVIEW_REQUIRED';$exitCode=2
            Write-QubLog 'Phase 2 was closed before reopening/backup recovery and visual confirmation completed.'
        }
    }
} catch {
    $result.error=$_.Exception.Message
    $result.error_position=$_.InvocationInfo.PositionMessage
    Write-QubLog ('ERROR: '+$result.error)
} finally {
    $result.elapsed_seconds=[int]((Get-Date)-$started).TotalSeconds
    Save-QubReport $result $reports $root 'QUB-WALLET-GUI-' $stamp
    Write-Host 'Report contains build logs and review receipts only, never wallet/backup files or entered passphrases.'
    Write-Host 'This accepts only the isolated Wallet security panel. Full Core integration and public signing remain separate.'
}
exit $exitCode
