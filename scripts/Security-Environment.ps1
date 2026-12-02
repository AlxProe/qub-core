# Shared by the Windows-only preparation and test launchers. PowerShell 5.1 compatible.
Set-StrictMode -Version Latest

function Write-QubLog([string]$Message) {
    Write-Host $Message
    if ($script:QubLogPath) { Add-Content -LiteralPath $script:QubLogPath -Value $Message -Encoding UTF8 }
}

function Invoke-QubNative([string]$File, [string[]]$Arguments, [switch]$Capture) {
    # Windows PowerShell 5.1 converts native stderr into ErrorRecords. These are
    # ordinary compiler progress/warnings unless the native exit status is nonzero.
    $prior = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $lines = New-Object 'System.Collections.Generic.List[string]'
    try {
        $global:LASTEXITCODE=$null
        & $File @Arguments 2>&1 | ForEach-Object {
            $line = [string]$_
            $lines.Add($line)
            if (-not $Capture) { Write-QubLog $line }
        }
        $code = $LASTEXITCODE
    } finally { $ErrorActionPreference = $prior }
    if ($null -eq $code -or $code -ne 0) {
        if ($Capture) { foreach ($line in $lines) { Write-QubLog $line } }
        throw ('Native command failed (exit {0}): {1} {2}' -f $code, [IO.Path]::GetFileName($File), ($Arguments -join ' '))
    }
    if ($Capture) { return ($lines -join "`n") }
}

function Assert-QubTestMachine {
    if ($env:COMPUTERNAME -ieq 'XPROE') { throw 'Stopped: XPROE is the validator laptop. Use the QUB testing mini PC.' }
    if ($env:OS -ne 'Windows_NT') { throw 'This launcher requires Windows on the QUB testing mini PC.' }
    if (-not [Environment]::Is64BitProcess) { throw '64-bit PowerShell is required. Start the supplied CMD launcher.' }
    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
    if ($arch -ine 'AMD64') { throw 'This package targets x64 Windows; ARM and x86 hosts are not supported by this launcher.' }
    if ($PSVersionTable.PSVersion -lt [version]'5.1') { throw 'PowerShell 5.1 or later is required.' }
    $identity=[Security.Principal.WindowsIdentity]::GetCurrent()
    $principal=New-Object Security.Principal.WindowsPrincipal($identity)
    if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Start the CMD with a normal double-click, not Run as administrator. Only the Microsoft installer will request elevation.' }
}

function Assert-QubManifest([string]$Root) {
    $manifestPath = Join-Path $Root 'SECURITY-SOURCE-MANIFEST.json'
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    if ($manifest.candidate_version -ne '1.8.9' -or $manifest.revision -ne 'private-security-review-r6') { throw 'Unexpected source manifest version/revision.' }
    $prefix = [IO.Path]::GetFullPath($Root).TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
    foreach ($entry in $manifest.files) {
        $full = [IO.Path]::GetFullPath((Join-Path $Root $entry.path))
        if (-not $full.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe source manifest path.' }
        if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { throw ('Missing package file: ' + $entry.path) }
        if ((Get-FileHash -LiteralPath $full -Algorithm SHA256).Hash -ine $entry.sha256) { throw ('Source changed or incomplete: ' + $entry.path) }
    }
    Write-QubLog 'Package source hashes verified (integrity check, not a publisher signature).'
}

function Get-QubPaths {
    $cargoHome = $env:CARGO_HOME
    if (-not $cargoHome) { $cargoHome = Join-Path $env:USERPROFILE '.cargo' }
    $rustupHome = $env:RUSTUP_HOME
    if (-not $rustupHome) { $rustupHome = Join-Path $env:USERPROFILE '.rustup' }
    foreach ($p in @($cargoHome, $rustupHome, $env:LOCALAPPDATA, $env:TEMP)) {
        if (-not $p -or -not [IO.Path]::IsPathRooted($p) -or $p.StartsWith('\\')) { throw 'Build/tool directories must be absolute local Windows paths.' }
    }
    return [pscustomobject]@{
        cargo_home = [IO.Path]::GetFullPath($cargoHome)
        rustup_home = [IO.Path]::GetFullPath($rustupHome)
        cargo_bin = Join-Path $cargoHome 'bin'
        cache = Join-Path $env:LOCALAPPDATA 'QUB\SecurityReview\v189-r2'
        target = Join-Path $env:LOCALAPPDATA 'QUB\SecurityReview\v189-r2\target'
    }
}

function Find-QubRustup($Paths) {
    $p = Join-Path $Paths.cargo_bin 'rustup.exe'
    if (Test-Path -LiteralPath $p -PathType Leaf) { return $p }
    $cmd = Get-Command rustup.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) { return $cmd.Source }
    return $null
}

function Get-QubVsInstances {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path -LiteralPath $vswhere -PathType Leaf)) { return @() }
    $raw = Invoke-QubNative $vswhere @('-all', '-products', '*', '-version', '[17.0,19.0)', '-format', 'json', '-utf8') -Capture
    if (-not $raw.Trim()) { return @() }
    return @($raw | ConvertFrom-Json)
}

function Find-QubVc($Instances) {
    foreach ($vs in @($Instances | Sort-Object { [version]$_.installationVersion } -Descending)) {
        if (-not $vs.isComplete -or -not $vs.isLaunchable) { continue }
        $versionFile = Join-Path $vs.installationPath 'VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt'
        $devcmd = Join-Path $vs.installationPath 'Common7\Tools\VsDevCmd.bat'
        if (-not (Test-Path -LiteralPath $versionFile) -or -not (Test-Path -LiteralPath $devcmd)) { continue }
        $v = (Get-Content -LiteralPath $versionFile -Raw).Trim()
        if ($v -notmatch '^\d+\.\d+\.\d+$') { continue }
        $bin = Join-Path $vs.installationPath ('VC\Tools\MSVC\' + $v + '\bin\Hostx64\x64')
        if ((Test-Path -LiteralPath (Join-Path $bin 'cl.exe')) -and (Test-Path -LiteralPath (Join-Path $bin 'link.exe')) -and (Test-Path -LiteralPath (Join-Path $bin 'lib.exe'))) {
            return [pscustomobject]@{ installation_path=$vs.installationPath; version=$v; devcmd=$devcmd; bin=$bin }
        }
    }
    return $null
}

function Find-QubSdk {
    $roots = @()
    foreach ($key in @('HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows Kits\Installed Roots')) {
        $item = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
        if ($item -and $item.PSObject.Properties['KitsRoot10'] -and -not [string]::IsNullOrWhiteSpace([string]$item.KitsRoot10)) { $roots += [string]$item.KitsRoot10 }
    }
    $roots += (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10')
    foreach ($root in @($roots | Select-Object -Unique)) {
        $libRoot = Join-Path $root 'Lib'
        if (-not (Test-Path -LiteralPath $libRoot)) { continue }
        $versions = @(Get-ChildItem -LiteralPath $libRoot -Directory | Where-Object { $_.Name -match '^10\.0\.\d+\.0$' } | Sort-Object { [version]$_.Name } -Descending)
        foreach ($v in $versions) {
            $required = @('bin\{0}\x64\rc.exe','bin\{0}\x64\mt.exe','Lib\{0}\um\x64\kernel32.lib','Lib\{0}\ucrt\x64\ucrt.lib','Include\{0}\um\Windows.h','Include\{0}\ucrt\stdio.h')
            $missing = @($required | Where-Object { -not (Test-Path -LiteralPath (Join-Path $root ($_ -f $v.Name))) })
            if ($missing.Count -eq 0) { return [pscustomobject]@{root=$root; version=$v.Name; rc=(Join-Path $root ('bin\' + $v.Name + '\x64\rc.exe'))} }
        }
    }
    return $null
}

function Get-QubPendingRestart {
    $keys = @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending','HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired')
    return @($keys | Where-Object { Test-Path -LiteralPath $_ })
}

function Get-QubInventory($Paths, [string]$Toolchain, [string]$SourceRoot) {
    $missing = New-Object 'System.Collections.Generic.List[string]'
    $rustup = Find-QubRustup $Paths
    $installed = $false
    $rustDiagnostic = $null
    if ($rustup) {
        try {
            $list = Invoke-QubNative $rustup @('toolchain','list') -Capture
            $installed = @($list -split "`n" | Where-Object { ($_ -split '\s+')[0] -eq $Toolchain }).Count -gt 0
        } catch { $rustDiagnostic=$_.Exception.Message }
    } else { $missing.Add('Rustup / Rust / Cargo') }
    if ($rustup -and -not $installed) { $missing.Add('Rust toolchain ' + $Toolchain) }
    $instances = @(Get-QubVsInstances)
    $vc = Find-QubVc $instances
    $sdk = Find-QubSdk
    if (-not $vc) { $missing.Add('MSVC x64 compiler + linker (Visual Studio 2022/2026 C++ tools)') }
    if (-not $sdk) { $missing.Add('Windows SDK: headers, libraries, rc.exe and mt.exe') }
    $disks = @()
    $minimumGiB=20
    if ($missing.Count -eq 0) { $minimumGiB=8 }
    $pathsToCheck = @($Paths.cargo_home, $Paths.rustup_home, $Paths.cache, $env:TEMP, $env:SystemRoot)
    foreach ($driveRoot in @($pathsToCheck | ForEach-Object { [IO.Path]::GetPathRoot($_) } | Select-Object -Unique)) {
        $drive = New-Object IO.DriveInfo($driveRoot)
        $disks += [pscustomobject]@{drive=$driveRoot; free_gib=[math]::Round($drive.AvailableFreeSpace / 1GB,2); minimum_gib=$minimumGiB}
    }
    $sourceDrive = New-Object IO.DriveInfo([IO.Path]::GetPathRoot($SourceRoot))
    if (@($disks | Where-Object { $_.drive -ieq $sourceDrive.Name }).Count -eq 0) {
        $disks += [pscustomobject]@{drive=$sourceDrive.Name;free_gib=[math]::Round($sourceDrive.AvailableFreeSpace / 1GB,2);minimum_gib=1}
    }
    $cargoOnPath = Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    return [pscustomobject]@{
        computer=$env:COMPUTERNAME; os_version=[Environment]::OSVersion.Version.ToString(); powershell=$PSVersionTable.PSVersion.ToString()
        rustup=$rustup; toolchain=$Toolchain; toolchain_installed=$installed; rust_diagnostic=$rustDiagnostic
        cargo_on_original_path=[bool]$cargoOnPath; vc=$vc; sdk=$sdk; vs_instances=$instances
        missing=@($missing.ToArray()); disks=$disks; pending_restart=@(Get-QubPendingRestart)
    }
}

function Show-QubInventory($Inventory) {
    Write-QubLog 'Complete prerequisite inventory:'
    Write-QubLog ('  Rustup detected: ' + [bool]$Inventory.rustup)
    Write-QubLog ('  Rust ' + $Inventory.toolchain + ': ' + $Inventory.toolchain_installed)
    Write-QubLog ('  MSVC x64 compiler/linker: ' + [bool]$Inventory.vc)
    Write-QubLog ('  Complete Windows SDK: ' + [bool]$Inventory.sdk)
    foreach ($d in $Inventory.disks) { Write-QubLog ('  Disk {0}: {1} GiB free; preparation requires {2} GiB' -f $d.drive,$d.free_gib,$d.minimum_gib) }
    foreach ($m in $Inventory.missing) { Write-QubLog ('  MISSING: ' + $m) }
    if ($Inventory.missing.Count -eq 0) { Write-QubLog '  All prerequisite files/toolchain found. Actual compile/link smoke checks follow.' }
}

function Get-QubDownload([string]$Uri, [string]$Destination) {
    if (-not $Uri.StartsWith('https://',[StringComparison]::OrdinalIgnoreCase)) { throw 'Download must use HTTPS.' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $parent = Split-Path -Parent $Destination
    $null = New-Item -ItemType Directory -Force -Path $parent
    $part = $Destination + '.partial'
    for ($attempt=1; $attempt -le 3; $attempt++) {
        try {
            Write-QubLog ('Downloading official prerequisite (attempt ' + $attempt + '/3): ' + $Uri)
            $progress = $ProgressPreference
            $ProgressPreference = 'SilentlyContinue'
            try { Invoke-WebRequest -UseBasicParsing -Uri $Uri -OutFile $part -TimeoutSec 180 -ErrorAction Stop } finally { $ProgressPreference=$progress }
            if ((Get-Item -LiteralPath $part).Length -lt 1000) { throw 'Downloaded executable is unexpectedly small.' }
            Move-Item -LiteralPath $part -Destination $Destination -Force
            return
        } catch {
            if ($attempt -eq 3) { throw }
            Start-Sleep -Seconds 2
        }
    }
}

function Assert-QubMicrosoftSignature([string]$File) {
    $sig = Get-AuthenticodeSignature -LiteralPath $File
    if ($sig.Status -ne 'Valid' -or -not $sig.SignerCertificate -or $sig.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -ne 'Microsoft Corporation') {
        throw 'Microsoft installer signature is not Valid for Microsoft Corporation. Nothing was executed.'
    }
}

function ConvertTo-QubArgumentString([string[]]$Values) {
    # Win32 CommandLineToArgvW quoting, including trailing slashes and quotes.
    return (($Values | ForEach-Object {
        if ($_ -notmatch '[\s"]' -and $_.Length -gt 0) { $_ }
        else { '"' + [regex]::Replace([regex]::Replace($_, '(\\*)"', '$1$1\"'), '(\\+)$', '$1$1') + '"' }
    }) -join ' ')
}

function Invoke-QubMicrosoftInstaller([string]$File, [string[]]$Arguments) {
    Assert-QubMicrosoftSignature $File
    Write-QubLog 'Starting Microsoft C++ tools/SDK installer. Accept the Microsoft UAC prompt. No automatic reboot is requested.'
    # Elevate the signed Microsoft installer only, not Cargo/build scripts.
    $p = Start-Process -FilePath $File -ArgumentList (ConvertTo-QubArgumentString $Arguments) -Verb RunAs -Wait -PassThru
    if ($null -eq $p.ExitCode) { throw 'Microsoft installer returned no exit code; installation is not accepted.' }
    return [int]$p.ExitCode
}

function Initialize-QubBuildEnvironment($Inventory, $Paths, [string]$Toolchain) {
    if (-not $Inventory.vc -or -not $Inventory.sdk -or -not $Inventory.toolchain_installed -or -not $Inventory.rustup) { throw 'Prerequisites incomplete. Run 00-Prepare-and-Check.cmd.' }
    # Capture the developer environment privately. Never write `set` output to logs:
    # it can contain unrelated credentials. Only allowlisted build variables survive.
    $env:QUB_REVIEW_VSDEVCMD = $Inventory.vc.devcmd
    try {
        $prior=$ErrorActionPreference; $ErrorActionPreference='Continue'
        try {
            $raw = @(& $env:ComSpec /d /s /c 'call "%QUB_REVIEW_VSDEVCMD%" -no_logo -arch=x64 -host_arch=x64 >nul && set' 2>&1)
            $code=$LASTEXITCODE
        } finally { $ErrorActionPreference=$prior }
    } finally { Remove-Item Env:\QUB_REVIEW_VSDEVCMD -ErrorAction SilentlyContinue }
    if ($code -ne 0) { throw 'Visual Studio developer environment could not be initialized.' }
    $allowed=@('Path','INCLUDE','LIB','LIBPATH','WindowsSdkDir','WindowsSDKVersion','WindowsSdkBinPath','WindowsSdkVerBinPath','UniversalCRTSdkDir','UCRTVersion','VCToolsInstallDir','VCToolsVersion','VCINSTALLDIR','VSINSTALLDIR','VSCMD_ARG_HOST_ARCH','VSCMD_ARG_TGT_ARCH')
    foreach ($line in $raw) {
        $text=[string]$line; $eq=$text.IndexOf('=')
        if ($eq -gt 0) { $name=$text.Substring(0,$eq); if ($allowed -contains $name) { [Environment]::SetEnvironmentVariable($name,$text.Substring($eq+1),'Process') } }
    }
    $env:CARGO_HOME=$Paths.cargo_home; $env:RUSTUP_HOME=$Paths.rustup_home
    $env:PATH=(Split-Path -Parent $Inventory.rustup) + ';' + $Paths.cargo_bin + ';' + $env:PATH
    $env:RUSTUP_TOOLCHAIN=$Toolchain
    $env:CARGO_TARGET_DIR=$Paths.target
    $env:CARGO_BUILD_JOBS='1'
    $env:CARGO_INCREMENTAL='0'
    $env:CARGO_PROFILE_DEV_DEBUG='0'
    $env:CARGO_PROFILE_TEST_DEBUG='0'
    $env:CARGO_HTTP_TIMEOUT='120'
    $env:CARGO_NET_RETRY='3'
    $env:QUB_BUILD_CONFIG='mainnet'
    foreach ($name in @('cl.exe','link.exe','lib.exe','rc.exe','mt.exe','rustc.exe','cargo.exe')) { $null=Get-Command $name -CommandType Application -ErrorAction Stop }
    $version=Invoke-QubNative 'rustc.exe' @('-vV') -Capture
    if ($version -notmatch '(?m)^release: 1\.100\.1\s*$' -or $version -notmatch '(?m)^host: x86_64-pc-windows-msvc\s*$') { throw 'Unexpected Rust compiler or target host.' }
    Write-QubLog $version
    Invoke-QubNative 'cargo.exe' @('--version')
}

function Invoke-QubToolchainSmoke([string]$Root, [string]$Directory) {
    $null=New-Item -ItemType Directory -Path $Directory -Force
    Push-Location $Directory
    try {
        $fixtures=Join-Path $Root 'scripts\security-fixtures'
        Invoke-QubNative 'rc.exe' @('/nologo','/fo','toolchain.res',(Join-Path $fixtures 'toolchain.rc'))
        Invoke-QubNative 'cl.exe' @('/nologo','/W4','/Fe:toolchain-c.exe','/Fo:toolchain.obj',(Join-Path $fixtures 'toolchain.c'),'toolchain.res')
        $c=Invoke-QubNative (Join-Path $Directory 'toolchain-c.exe') @() -Capture
        if ($c.Trim() -ne 'QUB_C_SDK_OK') { throw 'Unexpected C/SDK smoke output.' }
        Invoke-QubNative 'rustc.exe' @('--edition=2021','--crate-name','qub_toolchain_smoke',(Join-Path $fixtures 'toolchain.rs'),'-o','toolchain-rust.exe')
        $rust=Invoke-QubNative (Join-Path $Directory 'toolchain-rust.exe') @() -Capture
        if ($rust.Trim() -ne 'QUB_RUST_LINK_OK') { throw 'Unexpected Rust/linker smoke output.' }
        Write-QubLog 'PASS: resource compiler, C compiler, Windows SDK, linker, Rust compiler and executable startup.'
    } finally { Pop-Location }
}

function Save-QubReport($Result, [string]$Directory, [string]$Root, [string]$Prefix, [string]$Stamp) {
    $Result | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $Directory 'result.json') -Encoding UTF8
    $zip=Join-Path $Root ($Prefix + $Stamp + '.zip')
    Compress-Archive -LiteralPath $Directory -DestinationPath $zip -Force
    Write-Host ('REPORT: ' + $zip) -ForegroundColor Cyan
    Write-Host ('RESULT: ' + $Result.status) -ForegroundColor Yellow
}
