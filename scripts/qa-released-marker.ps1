[CmdletBinding()]
param([ValidateSet('standard','preview')][string]$Family,[ValidateSet('self','other')][string]$LastOwner)
$ErrorActionPreference='Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REF -ne 'refs/heads/qa/flow-released-lifecycle-62') { throw 'Isolated CI runner required' }
$base=Join-Path $env:LOCALAPPDATA 'Programs\native'
$discovery=Join-Path $env:LOCALAPPDATA 'native\components'
$marker=Join-Path $discovery 'native.flow.path'
$off=Join-Path $discovery 'native.flow.off'
$archive=Join-Path $env:LOCALAPPDATA 'native\Flow'
$reg='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$aa=@{
  standard=@{asset='Flow-Setup-0.3.4-x64.exe'; digest='f79359bbaf0e068030aa430b22eaea0cf95e65a9e5378947fcd5357ed3b723ef'; exe="$base\Flow\Flow.exe"; uninstall="$base\Flow\unins000.exe"; key="$reg\native.Flow_is1"; args='/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' };
  preview=@{asset='Flow-Preview-Setup-0.3.4-x64.exe'; digest='753e1a5647816f627027c23934a962af089ffa680cda8e4d77c62fbc0d80878b'; exe="$base\Flow Preview\Flow.exe"; uninstall="$base\Flow Preview\Uninstall.exe"; key="$reg\native.Flow.Preview_is1"; args='/silent' }
}
function Start-Checked($exe,$a) {
 $p=Start-Process -FilePath $exe -ArgumentList $a -PassThru
 try { $null=$p.Handle; if (!$p.WaitForExit(90000)) { $p.Kill(); throw 'Setup timeout' }; if ($p.ExitCode -ne 0) { throw "Setup exited $($p.ExitCode)" } } finally { $p.Dispose() }
}
function Install($k) {
 $i=$aa[$k]
 $file=Join-Path $env:RUNNER_TEMP $i.asset
 Invoke-WebRequest "https://github.com/native-rs/flow/releases/download/v0.3.4/$($i.asset)" -OutFile $file
 if ((Get-FileHash $file).Hash -ne $i.digest) { throw 'Wrong published bytes' }
 Start-Checked $file $i.args
 if (!(Test-Path -LiteralPath $i.exe) -or !(Test-Path -LiteralPath $i.uninstall) -or !(Test-Path -LiteralPath $i.key) -or [IO.File]::ReadAllText($marker) -ine $i.exe) { throw "$k did not install/register in its expected location" }
}
$other=if ($Family -eq 'standard') {'preview'} else {'standard'}
$i=$aa[$Family]
if ((Test-Path $discovery) -or (Test-Path $base) -or (Test-Path $archive)) { throw 'Expected a fresh profile' }
Install $Family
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
$report=[ordered]@{family=$Family; owner=$LastOwner; exactSetup=$i.digest; before=$before; after=$after; targetStillExists=($null -ne $after -and (Test-Path -LiteralPath $after)); markerCorrect=$ok; preservedOptOut=$true; preservedUserFixture=$true}
$report | ConvertTo-Json | Tee-Object evidence.json
if (!$ok) { throw 'Discovery record no longer matches a live installation' }
