[CmdletBinding()]
param([string]$Previous,[string]$Version,[string]$Candidate)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {throw 'Isolated CI runner required'}
if($env:GITHUB_REPOSITORY -cne 'native-rs/flow'){throw 'Wrong repository'}
$product=@{app='Flow'; id='native.flow'; exe='Flow.exe'; userDir='native/Flow'}
$known=@{
  '0.3.0'='6705c34e9a945d13e179f87c5be1fd2a2373bf78ad3542db2147951afa5194c5'
  '0.3.1'='5427c74cfbd2c7ef0e09f42031f25e1429fa82980e8c072ce3341088ca5e490b'
  '0.3.2'='fc57700506a893b36e17274bcccb86f81c949b46f7444afdf0006b5695d3fd65'
  '0.3.3'='3c543cb5276d5f3fb1095f3dbc30cdbc4fec63302e8742bd0d08e9a6bdbd39c4'
}
$sum=$known[$Previous];if(!$sum){throw 'Unknown historical installer'}
$isNSIS=$Previous -in @('0.3.0')
if($Version -notmatch '^\d+\.\d+\.\d+$' -or [version]$Version -le [version]$Previous){throw 'Invalid candidate version'}
$app=$product.app;$exeName=$product.exe;$id=$product.id
$dir=Join-Path $env:LOCALAPPDATA "Programs/native/$app Preview"
$arpRoot='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$key=Join-Path $arpRoot "native.$app.Preview_is1"
$markerDir=Join-Path $env:LOCALAPPDATA 'native/components'
$marker=Join-Path $markerDir "$id.path";$off=Join-Path $markerDir "$id.off"
$profile=Join-Path $env:LOCALAPPDATA $product.userDir
$link=Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\native.\$app Preview.lnk"
$send=Join-Path $env:APPDATA "Microsoft\Windows\SendTo\$app Preview.lnk"
$wsh=New-Object -ComObject WScript.Shell
function InvokeSetup([string]$file,[string]$arg) {
 $p=Start-Process -FilePath $file -ArgumentList $arg -PassThru
 try {$null=$p.Handle;if(!$p.WaitForExit(90000)){throw "Timeout: $file"};return $p.ExitCode}finally{$p.Dispose()}
}
function Sha($f){(Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant()}
function Snap {
 $state=[ordered]@{}
 foreach($f in Get-ChildItem -LiteralPath $dir -File -Force -Recurse|Sort-Object FullName){$state['file:'+$f.FullName.Substring($dir.Length)]=Sha $f.FullName}
 $ak=Get-Item -LiteralPath $key
 foreach($k in $ak.GetValueNames()|Sort-Object){$state['arp:'+$k]=@($ak.GetValueKind($k).ToString(),$ak.GetValue($k))}
 foreach($f in @($marker,$off,$sentinel,$link,$send)){if(Test-Path -LiteralPath $f -PathType Leaf){$state['artifact:'+$f]=Sha $f}}
 return $state|ConvertTo-Json -Compress -Depth 6
}
function RequireShellEntries {
 if(!(Test-Path -LiteralPath $link) -or $wsh.CreateShortcut($link).TargetPath -ine "$dir\$exeName"){throw 'Missing/misdirected original Start link'}
 if($id -eq 'native.flow'){
   $f=$wsh.CreateShortcut($send)
   $menu=Get-Item -LiteralPath 'HKCU:\Software\Classes\Directory\Background\shell\native.Flow.Preview\command'
   if($f.TargetPath -ine "$dir\$exeName" -or $f.Arguments -cne '--send-to' -or $menu.GetValue('') -ine ('"'+$dir+'\Flow.exe" --paste-here "%V\."')){throw 'Flow routing no longer matches the original path'}
 }
}
if((Test-Path -LiteralPath $dir) -or (Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $markerDir)){throw 'Not a clean tester'}
$c=(Resolve-Path -LiteralPath $Candidate).Path
$name="$app-Preview-Setup-$Previous-x64.exe"
$f=Join-Path $env:RUNNER_TEMP $name
Invoke-WebRequest "https://github.com/$env:GITHUB_REPOSITORY/releases/download/v$Previous/$name" -OutFile $f -TimeoutSec 90
if((Sha $f) -cne $sum){throw 'Wrong public historical installer bytes'}
$oldArgs=if($isNSIS){'/S'}else{'/silent'}
if((InvokeSetup $f $oldArgs) -ne 0){throw 'Original published installer failed'}
if((Get-ItemProperty $key).DisplayVersion -cne $Previous -or [IO.File]::ReadAllText($marker) -ine "$dir\$exeName"){throw 'Unexpected old install identity'}
RequireShellEntries
$null=New-Item $profile -ItemType Directory -Force
$sentinel=Join-Path $profile 'user-state-preserve.fixture'
[IO.File]::WriteAllText($sentinel,'synthetic user content')
[IO.File]::WriteAllText($off,'')
$foreign=Join-Path $dir 'user-note-preserve.fixture';[IO.File]::WriteAllText($foreign,'user-owned')
$obsolete=Join-Path $dir 'WebView2Loader.dll'; if(Test-Path $obsolete){throw 'Unexpected old owned obsolete path'}
[IO.File]::WriteAllText($obsolete,'unowned non-PE text fixture')
$oldExe=Sha (Join-Path $dir $exeName)
$un=Join-Path $dir 'Uninstall.exe';$original=[IO.File]::ReadAllBytes($un)
if($isNSIS){
# Foreign modified predecessor must remain intact; never adopt by path or name alone.
[IO.File]::WriteAllBytes($un,([byte[]]($original+0x00)))
$before=Snap
if((InvokeSetup $c '/silent') -eq 0 -or $before -cne (Snap)){throw 'Changed historical uninstaller was accepted or rejection mutated original user state'}
[IO.File]::WriteAllBytes($un,$original)
}
# Genuine predecessor with a locked owned file: decline/roll back without changing its state.
$before=Snap
$lock=[IO.File]::Open($un,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
try {$code=InvokeSetup $c '/silent'}finally{$lock.Dispose()}
if($code -eq 0 -or $before -cne (Snap)){throw 'Rollback on locked legacy uninstaller changed the original installation'}
# Same candidate, same public old install; no uninstall/reinstall dance.
$exit=InvokeSetup $c '/silent'; if($exit -ne 0){throw "Direct historical upgrade $Previous -> $Version failed ($exit)"}
if((Get-ItemProperty $key).DisplayVersion -cne $Version -or (Get-Item "$dir\$exeName").VersionInfo.ProductVersion -cne $Version -or [IO.File]::ReadAllText($marker) -ine "$dir\$exeName" -or $oldExe -ceq (Sha "$dir\$exeName")){throw 'Candidate did not replace the exact old installation'}
$ownArp=@(Get-ChildItem -LiteralPath $arpRoot | ForEach-Object { if(([string]$_.GetValue('InstallLocation')).TrimEnd('\') -ieq $dir.TrimEnd('\')) {$_.PSChildName} })
if($ownArp.Count -ne 1 -or $ownArp[0] -ine "native.$app.Preview_is1"){throw 'Duplicate or wrong installed app record'}
if(!(Test-Path $off) -or [IO.File]::ReadAllText($sentinel) -cne 'synthetic user content' -or [IO.File]::ReadAllText($obsolete) -cne 'unowned non-PE text fixture' -or [IO.File]::ReadAllText($foreign) -cne 'user-owned'){throw 'User settings, opt-out or foreign file changed'}
RequireShellEntries
$updated=Sha "$dir\$exeName"
if((InvokeSetup $un '/silent') -ne 0 -or (Test-Path $key) -or (Test-Path "$dir\$exeName") -or (Test-Path $marker) -or !(Test-Path $off) -or !(Test-Path $sentinel) -or !(Test-Path $obsolete) -or !(Test-Path $foreign)){throw 'Remove after upgrade damaged data or left installed state'}


if ((Test-Path -LiteralPath $link) -or (Test-Path -LiteralPath $send) -or (Test-Path -LiteralPath 'HKCU:\Software\Classes\Directory\Background\shell\native.Flow.Preview')){throw 'Removal left an original owned Start link, SendTo link or context menu'}
if ($isNSIS -and $id -eq 'native.flow') {
 # Repeat using existing harmless user state; the current main flow above already
 # established that the exact original integrates and uninstalls cleanly.
 if((InvokeSetup $f '/S') -ne 0){throw 'Could not recreate genuine previous install for user route test'}
 $verb='HKCU:\Software\Classes\Directory\Background\shell\native.Flow.Preview'
 $command=Join-Path $verb 'command'
 $customCommand='"C:\Windows\System32\notepad.exe" "%1"'
 Set-Item -LiteralPath $command -Value $customCommand
 $null=New-ItemProperty -LiteralPath $verb -Name 'user-owned-color' -Value 'preserve' -PropertyType String -Force
 $userShortcut=$wsh.CreateShortcut([string]$send);$userShortcut.TargetPath=$foreign;$userShortcut.Arguments='';$userShortcut.Save()
 $userLinkHash=Sha $send
 function AssertUserRoutes {
   if(!(Test-Path -LiteralPath $send) -or (Sha $send) -cne $userLinkHash -or $wsh.CreateShortcut([string]$send).TargetPath -ine $foreign){throw 'User-customized Send To entry changed'}
   if((Get-Item -LiteralPath $command).GetValue('') -cne $customCommand -or (Get-Item -LiteralPath $verb).GetValue('user-owned-color') -cne 'preserve'){throw 'User-customized directory menu changed'}
 }
 if((InvokeSetup $c '/silent') -ne 0 -or (Get-ItemProperty $key).DisplayVersion -cne $Version){throw 'Could not update in place with custom shell links'}
 AssertUserRoutes
 if((InvokeSetup $un '/silent') -ne 0 -or (Test-Path -LiteralPath $key) -or (Test-Path "$dir\$exeName")){throw 'Removal failed after preserving user routes'}
 AssertUserRoutes
 if([IO.File]::ReadAllText($foreign) -cne 'user-owned' -or !(Test-Path $off)){throw 'User files or opt-out disappeared'}
}

[ordered]@{userRoutePreservation=$isNSIS;app=$id;old=$Previous;candidate=$Version;oldSetup=$sum;newSetup=(Sha $c);oldExe=$oldExe;newExe=$updated;modifiedNsisRejected=$isNSIS;lockedRollback=$true;retainedUserState=$true;arpCountBeforeRemove=1;standalone=$true} | ConvertTo-Json | Tee-Object 'nsis-upgrade.json'
