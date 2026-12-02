#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$script:QubLogPath=$null
$root=Split-Path -Parent $PSScriptRoot
$stamp=(Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss')+'-'+[Guid]::NewGuid().ToString('N').Substring(0,8)
$reports=Join-Path $root ('security-reports\integration-'+$stamp)
$null=New-Item -ItemType Directory -Force -Path $reports
$script:QubLogPath=Join-Path $reports 'integration.log'
$result=[ordered]@{status='FAILED';version='1.8.9';revision='r6';phase='preflight';scope='Full Core debug fixture, isolated installer upgrade and synthetic wallets';full_core_isolated_accepted=$false;installer_fixture_accepted=$false;release_artifact_accepted=$false;trusted_signing_ready=$false;production_authorized=$false;steps=@()}
$exitCode=1;$started=Get-Date;$session=$null
. (Join-Path $PSScriptRoot 'Security-Environment.ps1')

function Assert-QubOrdinaryPath([string]$Path) {
    $current=[IO.Path]::GetFullPath($Path)
    while($current){
        if(Test-Path -LiteralPath $current){
            if((Get-Item -LiteralPath $current -Force).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Linked/reparse paths are not permitted for this test.'}
        }
        $parent=Split-Path -Parent $current
        if($parent -eq $current){break};$current=$parent
    }
}
function ConvertTo-QubArgument([string]$Value) {
    if($Value.Contains([char]0) -or $Value.Contains("`r") -or $Value.Contains("`n")){throw 'Invalid native argument.'}
    return '"'+[regex]::Replace([regex]::Replace($Value,'(\\*)"','$1$1\"'),'(\\+)$','$1$1')+'"'
}
function Invoke-QubReviewProcess([string]$File,[string[]]$Arguments,[int]$TimeoutSeconds=1200) {
    Write-QubLog ('Running '+[IO.Path]::GetFileName($File)+' '+($Arguments -join ' '))
    $info=New-Object Diagnostics.ProcessStartInfo
    $info.FileName=$File;$info.Arguments=($Arguments | ForEach-Object {ConvertTo-QubArgument $_}) -join ' '
    $info.UseShellExecute=$false;$info.CreateNoWindow=$false;$info.WorkingDirectory=$session
    $info.RedirectStandardOutput=$true;$info.RedirectStandardError=$true
    $process=New-Object Diagnostics.Process;$process.StartInfo=$info;$didStart=$false
    try{
        if(-not $process.Start()){throw 'Could not start review process.'}
        $didStart=$true
        $stdoutRead=$process.StandardOutput.ReadToEndAsync();$stderrRead=$process.StandardError.ReadToEndAsync()
        $deadline=(Get-Date).AddSeconds($TimeoutSeconds)
        while(-not $process.WaitForExit(500)){
            if((Get-Date) -gt $deadline){$process.Kill();$process.WaitForExit();throw 'Review process timed out; no pass recorded.'}
        }
        if($process.ExitCode -ne 0){throw ('Review process failed: '+[IO.Path]::GetFileName($File)+' / exit '+$process.ExitCode)}
    } finally {
        if($didStart -and -not $process.HasExited){$process.Kill();$process.WaitForExit()}
        if($didStart){
            foreach($pending in @($stdoutRead,$stderrRead)){
                $captured=$pending.GetAwaiter().GetResult()
                if($captured){Write-QubLog $captured.TrimEnd()}
            }
        }
        $process.Dispose()
    }
}
function Get-QubInnoCompiler($Paths) {
    $private=Join-Path $Paths.cache 'tools\Inno-6.7.4'
    $candidates=@((Join-Path $private 'ISCC.exe'))
    $command=Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if($command){$candidates+=$command.Source}
    foreach($base in @(${env:ProgramFiles(x86)},$env:ProgramFiles,(Join-Path $env:LOCALAPPDATA 'Programs'))){
        if($base){foreach($version in @('6','7')){$candidates+=Join-Path $base ('Inno Setup '+$version+'\ISCC.exe')}}
    }
    foreach($hive in @('HKCU:','HKLM:')){
        foreach($branch in @('Software','Software\WOW6432Node')){
            foreach($major in @('6','7')){
                $key=$hive+'\'+$branch+'\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup '+$major+'_is1'
                if(Test-Path -LiteralPath $key){
                    $entry=Get-ItemProperty -LiteralPath $key
                    if($entry.PSObject.Properties['InstallLocation'] -and $entry.InstallLocation){$candidates+=Join-Path $entry.InstallLocation 'ISCC.exe'}
                }
            }
        }
    }
    foreach($path in $candidates){
        if(-not(Test-Path -LiteralPath $path -PathType Leaf)){continue}
        $signature=Get-AuthenticodeSignature -LiteralPath $path
        $version=(Get-Item -LiteralPath $path).VersionInfo.FileVersion
        if($signature.Status -eq 'Valid' -and $signature.SignerCertificate -and $signature.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -eq 'Pyrsys B.V.' -and [version]$version -ge [version]'6.4.2'){
            Write-QubLog ('Using verified Inno Setup '+$version);return $path
        }
    }
    Write-QubLog 'Installing official Inno Setup 6.7.4 for the current user; no restart.'
    $download=Join-Path $Paths.cache 'downloads\innosetup-6.7.4.exe'
    Get-QubDownload 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe' $download
    if((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ine 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c'){throw 'Inno Setup download hash mismatch.'}
    $signature=Get-AuthenticodeSignature -LiteralPath $download
    if($signature.Status -ne 'Valid' -or -not $signature.SignerCertificate -or $signature.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -ne 'Pyrsys B.V.'){throw 'Inno Setup publisher verification failed.'}
    Invoke-QubReviewProcess $download @('/CURRENTUSER','/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/NOICONS','/TASKS=',('/DIR='+$private)) 600
    $compiler=Join-Path $private 'ISCC.exe'
    if(-not(Test-Path -LiteralPath $compiler -PathType Leaf)){throw 'Inno Setup did not install its compiler.'}
    $signature=Get-AuthenticodeSignature -LiteralPath $compiler
    if($signature.Status -ne 'Valid' -or -not $signature.SignerCertificate -or $signature.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -ne 'Pyrsys B.V.'){throw 'Installed compiler identity failed verification.'}
    return $compiler
}
function Get-QubProtectedInstallState {
    $rows=@()
    foreach($hive in @('HKCU:','HKLM:')){
        foreach($key in @('8E24D6B6-51BE-4C5C-9C01-0B3F3A000100','2D0E5C31-5E3E-4B1C-9C9C-0B3F3A000110')){
            $path=$hive+'\Software\Microsoft\Windows\CurrentVersion\Uninstall\{'+$key+'}_is1'
            $values=$null
            if(Test-Path -LiteralPath $path){$values=Get-ItemProperty -LiteralPath $path | Select-Object * -ExcludeProperty PSPath,PSParentPath,PSChildName,PSDrive,PSProvider}
            $orderedValues=[ordered]@{}
            if($values){foreach($p in @($values.PSObject.Properties | Sort-Object Name)){$orderedValues[$p.Name]=$p.Value}}
            $rows+=[ordered]@{key=$path;value=$orderedValues}
        }
    }
    foreach($base in @([Environment]::GetFolderPath('Desktop'),[Environment]::GetFolderPath('Programs'))){
        foreach($name in @('Qubit Coin Core','QUB Core','Qubit Coin Core Testnet','QUB Core Testnet')){
            $path=if($base -eq [Environment]::GetFolderPath('Programs')){Join-Path $base ($name+'\'+$name+'.lnk')}else{Join-Path $base ($name+'.lnk')}
            $digest=if(Test-Path -LiteralPath $path -PathType Leaf){(Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash}else{'ABSENT'}
            $rows+=[ordered]@{shortcut=$path;sha256=$digest}
        }
    }
    return ($rows | ConvertTo-Json -Depth 10 -Compress)
}
function Assert-QubFixtureInstall([string]$Directory,[string]$Nonce) {
    Assert-QubOrdinaryPath $Directory
    $marker=Join-Path $Directory 'QUB-CORE-INTEGRATION-REVIEW.json'
    Assert-QubOrdinaryPath $marker
    $value=Get-Content -Raw -LiteralPath $marker | ConvertFrom-Json
    if($value.schema -ne 1 -or $value.purpose -ne 'qub-full-core-synthetic-integration' -or [IO.Path]::GetFullPath($value.root) -cne [IO.Path]::GetFullPath($Directory)){throw 'Fixture ownership marker mismatch.'}
    $key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\QUB-Core-Private-Review-'+$Nonce+'_is1'
    $reg=Get-ItemProperty -LiteralPath $key
    if([IO.Path]::GetFullPath($reg.'Inno Setup: App Path').TrimEnd('\') -ine [IO.Path]::GetFullPath($Directory).TrimEnd('\')){throw 'Installer selected the wrong directory.'}
    return $key
}
function Get-QubFixtureHashes([string]$Directory) {
    $hashes=[ordered]@{}
    foreach($relative in @('config\mainnet.toml','config\review-preserve.txt','data\mainnet\wallet.json','data\mainnet\wallet.json.vault','data\ethereum-wallets.json','data\ethereum-wallets.json.vault','data\qub-core-gui-settings.json')){
        $path=Join-Path $Directory $relative
        Assert-QubOrdinaryPath $path
        if(Test-Path -LiteralPath $path -PathType Leaf){$hashes[$relative]=(Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash}
    }
    if($hashes.Count -lt 5){throw 'Fixture preservation files missing.'}
    return $hashes
}
function Assert-QubHashesEqual($Expected,[string]$Directory){
    foreach($relative in $Expected.Keys){
        $path=Join-Path $Directory $relative
        Assert-QubOrdinaryPath $path
        if(-not(Test-Path -LiteralPath $path -PathType Leaf) -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -cne $Expected[$relative]){throw ('Installer changed protected fixture data: '+$relative)}
    }
}
function Assert-QubCoreReceipt([string]$Directory,[int]$Phase){
    $path=Join-Path $Directory ('full-core-phase-'+$Phase+'.json')
    Assert-QubOrdinaryPath $path
    $receipt=Get-Content -Raw -LiteralPath $path | ConvertFrom-Json
    Copy-Item -LiteralPath $path -Destination $reports
    if($receipt.status -eq 'REVIEW_REQUIRED'){throw 'REVIEW_REQUIRED: Core window was closed before visual acceptance.'}
    if($receipt.status -ne 'PASS_FULL_CORE_ISOLATED'){throw ('Full Core integration failed: '+$receipt.error)}
    if($receipt.schema -ne 1 -or $receipt.version -ne '1.8.9' -or $receipt.phase -ne $Phase -or $receipt.production_authorized -ne $false -or $receipt.public_signing_ready -ne $false -or $null -ne $receipt.error){throw 'Unexpected full Core review receipt.'}
    foreach($flag in @('full_core_constructed','first_local_snapshot','logo_loaded','public_views_redacted','authenticated_keys_preserved','locked_signing_rejected','mining_scope_enforced','visual_confirmed')){
        if($receipt.$flag -ne $true){throw ('Core review observation missing: '+$flag)}
    }
    if($Phase -eq 2 -and $receipt.reopened_locked -ne $true){throw 'Fresh-process locked startup was not confirmed.'}
}
try{
    Assert-QubTestMachine
    Set-Location $root;Assert-QubManifest $root
    $result.source_manifest_sha256=(Get-FileHash -LiteralPath (Join-Path $root 'SECURITY-SOURCE-MANIFEST.json') -Algorithm SHA256).Hash.ToLowerInvariant()
    $policy=Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'security-prerequisites.json') | ConvertFrom-Json
    $paths=Get-QubPaths;$inventory=Get-QubInventory $paths $policy.rust_toolchain $root
    Show-QubInventory $inventory
    if($inventory.missing.Count -gt 0){throw ('Missing prerequisites: '+($inventory.missing -join '; ')+'. Run 00-Prepare-and-Check.cmd.')}
    if($inventory.pending_restart.Count -gt 0 -or @($inventory.vs_instances | Where-Object {$_.PSObject.Properties['isRebootRequired'] -and $_.isRebootRequired}).Count -gt 0){throw 'Complete the testing mini PC pending restart first.'}
    if(@($inventory.disks | Where-Object {$_.free_gib -lt 8}).Count -gt 0){throw 'At least 8 GiB free is required.'}
    Initialize-QubBuildEnvironment $inventory $paths $policy.rust_toolchain
    $session=Join-Path $paths.cache ('integration-sessions\'+$stamp)
    if(Test-Path -LiteralPath $session){throw 'Refusing to reuse a fixture session.'}
    Assert-QubOrdinaryPath $session
    $null=New-Item -ItemType Directory -Path $session
    $protectedBefore=Get-QubProtectedInstallState
    $result.phase='installer-prerequisite';$iscc=Get-QubInnoCompiler $paths
    $result.compiler_version=(Get-Item -LiteralPath $iscc).VersionInfo.FileVersion
    $result.phase='native-build'
    $target='x86_64-pc-windows-msvc'
    Invoke-QubNative 'cargo.exe' @('fetch','--locked','--target',$target)
    Invoke-QubNative 'cargo.exe' @('test','--locked','--offline','--target',$target,'--bin','qub-core','--features','hf189-review','hf189_review::tests','--','--test-threads=1','--nocapture')
    Invoke-QubNative 'cargo.exe' @('build','--locked','--offline','--target',$target,'--bin','qub-core','--features','hf189-review')
    $exe=Join-Path $paths.target ($target+'\debug\qub-core.exe')
    $metadata=(Get-Item -LiteralPath $exe).VersionInfo
    if($metadata.ProductName -cne 'QUB Core' -or $metadata.ProductVersion -cne '1.8.9'){throw 'Core executable metadata mismatch.'}
    if((Get-AuthenticodeSignature -LiteralPath $exe).Status -ne 'NotSigned'){throw 'This explicitly unsigned private review expected NotSigned.'}
    $result.review_executable_sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    $payload=Join-Path $session 'payload';$null=New-Item -ItemType Directory -Path $payload
    Copy-Item -LiteralPath $exe -Destination (Join-Path $payload 'QUB-Core.exe')
    foreach($dir in @('config','assets')){Copy-Item -LiteralPath (Join-Path $root $dir) -Destination $payload -Recurse}
    $null=New-Item -ItemType Directory -Path (Join-Path $payload 'tools')
    Set-Content -LiteralPath (Join-Path $payload 'tools\REVIEW-ONLY.txt') -Value 'Private fixture. Not a public release.'
    foreach($file in @('README-MINER-WINDOWS.md','RELEASE_NOTES-v1.8.9.md')){Copy-Item -LiteralPath (Join-Path $root $file) -Destination $payload}
    Set-Content -LiteralPath (Join-Path $payload 'SHA256SUMS.txt') -Value ($result.review_executable_sha256+'  QUB-Core.exe') -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $payload 'config\review-preserve.txt') -Value 'original fixture config must survive'
    $nonce=[Guid]::NewGuid().ToString('N')
    $install=Join-Path $session 'old-product-directory'
    $newDefault=Join-Path $session 'new-default-must-not-be-used'
    $output=Join-Path $session 'installers';$null=New-Item -ItemType Directory -Path $output
    $common=@(('/DMyAppSource='+$payload),'/DQubPrivateReview',('/DQubReviewNonce='+$nonce),('/DQubReviewDefaultDir='+$newDefault),('/O'+$output))
    $scriptFile=Join-Path $root 'installer\QUB-Core.iss'
    $result.phase='compile-installer-fixtures'
    Invoke-QubReviewProcess $iscc ($common+@('/DQubReviewBaseline',$scriptFile)) 600
    Invoke-QubReviewProcess $iscc ($common+@($scriptFile)) 600
    $baseline=Join-Path $output 'QUB-Core-v1.8.8-Windows-x64-mainnet-Setup.exe'
    $upgrade=Join-Path $output 'QUB-Core-v1.8.9-Windows-x64-mainnet-Setup.exe'
    foreach($file in @($baseline,$upgrade)){if(-not(Test-Path -LiteralPath $file -PathType Leaf)){throw 'Expected installer fixture was not built.'}}
    $installArgs=@('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/NOCLOSEAPPLICATIONS','/NORESTARTAPPLICATIONS','/TASKS=startmenuicon,desktopicon')
    $result.phase='baseline-fixture-install'
    Invoke-QubReviewProcess $baseline ($installArgs+@('/DIR='+$install)) 180
    # Baseline uses the old installer identity/layout with current inert test
    # payload. This is not a claim that the published v1.8.8 binary was executed.
    $marker=@{schema=1;purpose='qub-full-core-synthetic-integration';root=$install}
    [IO.File]::WriteAllText((Join-Path $install 'QUB-CORE-INTEGRATION-REVIEW.json'),($marker | ConvertTo-Json),(New-Object Text.UTF8Encoding($false)))
    $fixtureKey=Assert-QubFixtureInstall $install $nonce
    Invoke-QubReviewProcess (Join-Path $payload 'QUB-Core.exe') @('--hf189-review','prepare',$install) 180
    $legacyHashes=Get-QubFixtureHashes $install
    Set-Content -LiteralPath (Join-Path $payload 'config\review-preserve.txt') -Value 'replacement must be skipped by installer'
    Invoke-QubReviewProcess $iscc ($common+@($scriptFile)) 600
    $result.phase='upgrade-preserves-legacy-wallets'
    Invoke-QubReviewProcess $upgrade $installArgs 180
    $null=Assert-QubFixtureInstall $install $nonce
    if(Test-Path -LiteralPath $newDefault){throw 'Upgrade created a new default installation instead of retaining the existing directory.'}
    Assert-QubHashesEqual $legacyHashes $install
    $result.legacy_wallet_and_config_preserved=$true
    $oldShortcut='QUB Legacy Review '+$nonce;$newShortcut='QUB Core Review '+$nonce
    $desktop=[Environment]::GetFolderPath('Desktop');$programs=[Environment]::GetFolderPath('Programs')
    foreach($path in @((Join-Path $desktop ($oldShortcut+'.lnk')),(Join-Path $programs ($oldShortcut+'\'+$oldShortcut+'.lnk')))){
        if(Test-Path -LiteralPath $path){throw 'Replaced fixture shortcut was not retired.'}
    }
    foreach($path in @((Join-Path $desktop ($newShortcut+'.lnk')),(Join-Path $programs ($newShortcut+'\'+$newShortcut+'.lnk')))){
        if(-not(Test-Path -LiteralPath $path)){throw 'New fixture shortcut missing.'}
    }
    $result.shortcut_rename_verified=$true
    $installedExe=Join-Path $install 'QUB-Core.exe'
    if((Get-FileHash -LiteralPath $installedExe -Algorithm SHA256).Hash -ine $result.review_executable_sha256){throw 'Installed Core bytes differ from the built candidate.'}
    $result.phase='full-core-phase-1'
    Write-QubLog 'The full Core window opens. Automatic fixture checks run first. Then tick the visual confirmation and choose Accept this view and continue.'
    Invoke-QubReviewProcess $installedExe @('--hf189-review','1',$install) 1200
    Assert-QubCoreReceipt $install 1
    $encryptedHashes=Get-QubFixtureHashes $install
    if($encryptedHashes.Count -ne 7){throw 'Encrypted vault files missing after phase 1.'}
    $result.phase='upgrade-preserves-encrypted-wallets'
    Invoke-QubReviewProcess $upgrade $installArgs 180
    Assert-QubHashesEqual $encryptedHashes $install
    $result.encrypted_wallet_and_config_preserved=$true
    $result.phase='full-core-phase-2'
    Invoke-QubReviewProcess $installedExe @('--hf189-review','2',$install) 1200
    Assert-QubCoreReceipt $install 2
    $finalHashes=Get-QubFixtureHashes $install
    foreach($file in @('data\mainnet\wallet.json.vault','data\ethereum-wallets.json.vault')){if($finalHashes[$file] -cne $encryptedHashes[$file]){throw 'Reopening unexpectedly rewrote encrypted key material.'}}
    $result.phase='fixture-uninstall'
    $null=Assert-QubFixtureInstall $install $nonce
    Invoke-QubReviewProcess (Join-Path $install 'unins000.exe') @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART') 180
    if(Test-Path -LiteralPath $fixtureKey){throw 'Fixture uninstall registry entry remains.'}
    foreach($file in @('data\mainnet\wallet.json.vault','data\ethereum-wallets.json.vault')){
        if((Get-FileHash -LiteralPath (Join-Path $install $file) -Algorithm SHA256).Hash -cne $encryptedHashes[$file]){throw 'Uninstaller changed an unowned fixture wallet.'}
    }
    if((Get-QubProtectedInstallState) -cne $protectedBefore){throw 'Protected production installation registry/shortcut state changed.'}
    $result.production_installation_state_unchanged=$true
    $result.fixture_uninstall_preserved_wallets=$true
    $result.full_core_isolated_accepted=$true;$result.installer_fixture_accepted=$true
    $result.phase='complete';$result.status='PASS_CORE_AND_INSTALLER_FIXTURE';$exitCode=0
} catch {
    $result.error=$_.Exception.Message;$result.error_position=$_.InvocationInfo.PositionMessage
    if($result.error.StartsWith('REVIEW_REQUIRED:')){$result.status='REVIEW_REQUIRED';$exitCode=2}
    Write-QubLog ('ERROR: '+$result.error)
} finally {
    $result.elapsed_seconds=[int]((Get-Date)-$started).TotalSeconds
    # Export an explicit allowlist; fixture data, keys and executables stay local.
    Save-QubReport $result $reports $root 'QUB-INTEGRATION-' $stamp
    Write-Host 'Only the marked disposable installer identity was used. No publishing or production upgrade was performed.'
    Write-Host 'The private debug executable is NOT the release artifact. Do not copy it over your installed Core.'
}
exit $exitCode
