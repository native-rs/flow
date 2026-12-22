[CmdletBinding()]
param([ValidateSet('standard','preview')][string]$Family,[ValidateSet('self','other')][string]$LastOwner,[ValidateSet('0.3.3','0.3.4','0.3.5','0.3.6','0.3.7')][string]$Previous)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_ACTIONS -ne 'true') { throw 'Isolated CI runner required' }
$base=Join-Path $env:LOCALAPPDATA 'Programs\native'
$discovery=Join-Path $env:LOCALAPPDATA 'native\components'
$marker=Join-Path $discovery 'native.flow.path'
$off=Join-Path $discovery 'native.flow.off'
$archive=Join-Path $env:LOCALAPPDATA 'native\Flow'
$reg='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$publishedDigests=@{
  '0.3.3'=@{standard='d2ff9a43ff670507599cbcecce42ec657f45849fa3f75e064dd41b24ffc20575'; preview='3c543cb5276d5f3fb1095f3dbc30cdbc4fec63302e8742bd0d08e9a6bdbd39c4'}
  '0.3.4'=@{standard='f79359bbaf0e068030aa430b22eaea0cf95e65a9e5378947fcd5357ed3b723ef'; preview='753e1a5647816f627027c23934a962af089ffa680cda8e4d77c62fbc0d80878b'}
  '0.3.5'=@{standard='9f7ed6cb7732208442e45754f13cd592ad52acf5207b560c4e1167a52ed84623'; preview='26a117b3eeb58a3dd127cf6a71c604ddec3807d03cd4b787c139745ce37abe5f'}
  '0.3.7'=@{standard='9d70030e9611678e4ecb663bd9185b7c753edb44ec2ffcff465e78d3e10309e7'; preview='64c338d261175fd7534ef248ec57161cffa0c4aded5e50e63abdddf75839f61d'}
  '0.3.6'=@{standard='3044339d26e78a452ce14ec675bebaa6a3f790c71bd4473d667b39232ae05adc'; preview='134ba8ab8eea33ee4747049969de4ecf56e5050aeed5ca406da7802f56a37bfa'}
}
$aa=@{
  standard=@{asset="Flow-Setup-${Previous}-x64.exe"; digest=$publishedDigests[$Previous].standard; exe="$base\Flow\Flow.exe"; uninstall="$base\Flow\unins000.exe"; key="$reg\native.Flow_is1"; args='/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' };
  preview=@{asset="Flow-Preview-Setup-${Previous}-x64.exe"; digest=$publishedDigests[$Previous].preview; exe="$base\Flow Preview\Flow.exe"; uninstall="$base\Flow Preview\Uninstall.exe"; key="$reg\native.Flow.Preview_is1"; args='/silent' }
}
function Start-Checked($exe,$a) {
 $p=Start-Process -FilePath $exe -ArgumentList $a -PassThru
 try { $null=$p.Handle; if (!$p.WaitForExit(90000)) { $p.Kill(); throw 'Setup timeout' }; if ($p.ExitCode -ne 0) { throw "Setup exited $($p.ExitCode)" } } finally { $p.Dispose() }
}
function Install($k) {
 $i=$aa[$k]
 $file=Join-Path $env:RUNNER_TEMP $i.asset
 Invoke-WebRequest "https://github.com/native-rs/flow/releases/download/v${Previous}/$($i.asset)" -OutFile $file
 if ((Get-FileHash $file).Hash -ne $i.digest) { throw 'Wrong published bytes' }
 Start-Checked $file $i.args
 if (!(Test-Path -LiteralPath $i.exe) -or !(Test-Path -LiteralPath $i.uninstall) -or !(Test-Path -LiteralPath $i.key) -or (Get-ItemProperty $i.key).DisplayVersion -ne $Previous -or [IO.File]::ReadAllText($marker) -ine $i.exe) { throw "$k did not install/register in its expected location" }
}
$other=if ($Family -eq 'standard') {'preview'} else {'standard'}
$i=$aa[$Family]
if ((Test-Path $discovery) -or (Test-Path $base) -or (Test-Path $archive)) { throw 'Expected a fresh profile' }
Install $Family
$release=(Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
$artifact=if ($Family -eq 'standard') { "Flow-Setup-$release-x64.exe" } else { "Flow-Preview-Setup-$release-x64.exe" }
$candidate=(Get-Item -LiteralPath "candidates/$Family/$artifact").FullName
$candidateHash=(Get-FileHash $candidate).Hash
# Verify the delivered SDK installer against the real older package, including rollback.
if ($Family -eq 'preview' -and $LastOwner -eq 'self') {
 function Snapshot {
  $root=Split-Path $i.exe
  $snap=[ordered]@{}
  foreach ($existing in (Get-ChildItem -LiteralPath $root -Recurse -File -Force | Sort-Object FullName)) {
    $snap["file:$($existing.FullName.Substring($root.Length))"]=(Get-FileHash -LiteralPath $existing.FullName).Hash
  }
  $arp=Get-Item -LiteralPath $i.key
  foreach ($n in ($arp.GetValueNames() | Sort-Object)) { $snap["arp:$n"]=@($arp.GetValueKind($n).ToString(),$arp.GetValue($n)) }
  $snap.marker=(Get-FileHash $marker).Hash
  $snap | ConvertTo-Json -Compress -Depth 6
 }
 $beforeLock=Snapshot
 $lock=[IO.File]::Open($i.uninstall,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
 try {
   $p=Start-Process $candidate -ArgumentList $i.args -PassThru
   try { $null=$p.Handle; if (!$p.WaitForExit(90000)) { $p.Kill(); throw 'Locked upgrade timed out' }; $exit=$p.ExitCode } finally { $p.Dispose() }
 } finally { $lock.Dispose() }
 if ($exit -eq 0 -or $beforeLock -cne (Snapshot)) { throw 'A locked installer must fail without changing file hashes, marker or ARP values' }
 Write-Host "Locked older Uninstall.exe: rejected, ARP + installed files unchanged; retrying same $candidateHash"
}
Start-Checked $candidate $i.args
if (!(Test-Path -LiteralPath $i.exe) -or (Get-Item $i.exe).VersionInfo.ProductVersion -ne $release -or [IO.File]::ReadAllText($marker) -ine $i.exe -or (Get-ItemProperty $i.key).DisplayVersion -ne $release) { throw 'Upgrade failed' }
[ordered]@{family=$Family;version=(Get-Item $i.exe).VersionInfo.ProductVersion;installedBytes=(Get-Item $i.exe).Length;installedSha=(Get-FileHash $i.exe).Hash;publicSetup=$candidateHash} | ConvertTo-Json | Tee-Object 'installed-engine.json'
if ($LastOwner -eq 'other') { Install $other }
[IO.File]::WriteAllText($off,'')
New-Item $archive -ItemType Directory -Force | Out-Null
$sentinel=Join-Path $archive 'user-history-fixture.txt'
[IO.File]::WriteAllText($sentinel,'preserve user history')
$before=[IO.File]::ReadAllText($marker)
Start-Checked $i.uninstall $i.args
if ((Test-Path $i.key) -or (Test-Path $i.exe) -or !(Test-Path $off) -or [IO.File]::ReadAllText($sentinel) -cne 'preserve user history') { throw 'Removal affected program identity, opt-out or fixture unexpectedly' }
$after=if (Test-Path $marker) {[IO.File]::ReadAllText($marker)} else {$null}
$ok=if ($LastOwner -eq 'other') { $before -ieq $aa[$other].exe -and $after -ceq $before -and (Test-Path $aa[$other].exe) } else { $null -eq $after }
$report=[ordered]@{family=$Family; owner=$LastOwner; previous=$Previous; historicalSetup=$i.digest; candidateSetup=$candidateHash; ref=$env:GITHUB_SHA; before=$before; after=$after; targetStillExists=($null -ne $after -and (Test-Path -LiteralPath $after)); markerCorrect=$ok; preservedOptOut=$true; preservedUserFixture=$true}
$report | ConvertTo-Json | Tee-Object evidence.json
if (!$ok) { throw 'Discovery record no longer matches a live installation' }
