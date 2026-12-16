$ErrorActionPreference = 'Stop'
if ($env:GITHUB_REPOSITORY -ne 'native-rs/flow' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_HEAD_REF -ne 'qa/flow-034-upgrade') {
  throw 'Upgrade evidence is confined to the hosted Flow QA PR.'
}

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System.Runtime.InteropServices;
public class FlowUpgradeScreen {
  [StructLayout(LayoutKind.Sequential)] public struct Box { public int l,t,r,b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr w, out Box rect);
  [DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
}
'@
$keyboard = New-Object -ComObject WScript.Shell
$work = Join-Path $env:RUNNER_TEMP 'flow-034-qa'
$out = New-Item -ItemType Directory -Force 'qa-flow-034-output'
$null = New-Item -ItemType Directory -Force $work
$oldTag = 'v0.3.3'
$published = 'https://github.com/native-rs/flow/releases/download/' + $oldTag
$builtApp = (Resolve-Path 'target/release/Flow.exe').Path
$appHash = (Get-FileHash -LiteralPath $builtApp -Algorithm SHA256).Hash
$marker = Join-Path $env:LOCALAPPDATA 'native/components/native.flow.path'
$rootArp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$core = Join-Path $env:LOCALAPPDATA 'native/core/settings.v1.json'
if (Test-Path -LiteralPath $core) { throw 'Expected no shared Core settings before this QA' }
$null = New-Item -ItemType Directory -Force (Split-Path $core)
'{"schema":1,"shared":{"theme":"dark","notifications":false},"shortcuts":{}}' | Set-Content -LiteralPath $core -Encoding utf8NoBOM
$coreHash = (Get-FileHash -LiteralPath $core).Hash

function Invoke-VerifiedSetup ([string]$path,[string]$args,[string]$step) {
  $p = Start-Process -FilePath $path -ArgumentList $args -PassThru
  if (!$p.WaitForExit(90000) -or $p.ExitCode) { throw "$step failed or timed out" }
}
function Wait-Until ($check,[string]$why,[int]$seconds = 14) {
  $end = [DateTime]::UtcNow.AddSeconds($seconds)
  do {
    if (& $check) { return }
    Start-Sleep -Milliseconds 100
  } while ([DateTime]::UtcNow -lt $end)
  throw "Timed out: $why"
}
function Get-FlowJob ([string]$path) {
  try { return Get-Content -LiteralPath $path -Raw | ConvertFrom-Json }
  catch { return $null }
}
function Send-FlowKey ($app,[string]$key) {
  [void]$keyboard.AppActivate($app.Id)
  Wait-Until { [FlowUpgradeScreen]::GetForegroundWindow() -eq $app.MainWindowHandle } 'Flow foreground'
  $keyboard.SendKeys($key)
  Start-Sleep -Milliseconds 140
}
function Find-FocusedButton ($app) {
  try {
    $e = [Windows.Automation.AutomationElement]::FocusedElement
    if ($e.Current.ProcessId -eq $app.Id -and
        $e.Current.ControlType -eq [Windows.Automation.ControlType]::Button) { return $e }
  } catch [Windows.Automation.ElementNotAvailableException] { return $null }
}
function Save-Queue ($app,[string]$name) {
  $rect = New-Object 'FlowUpgradeScreen+Box'
  if (![FlowUpgradeScreen]::GetWindowRect($app.MainWindowHandle,[ref]$rect)) { throw 'Flow HWND not available' }
  $im = New-Object Drawing.Bitmap(($rect.r-$rect.l),($rect.b-$rect.t))
  $g = [Drawing.Graphics]::FromImage($im)
  try {
    $g.CopyFromScreen($rect.l,$rect.t,0,0,$im.Size)
    $im.Save((Join-Path $out.FullName "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
  } finally { $g.Dispose(); $im.Dispose() }
}
function Test-AppState ($exe,$arp,$otherArp,$linkName,$menu,[string]$expected) {
  if ((Get-ItemPropertyValue -Path $arp -Name DisplayVersion) -ne $expected -or (Test-Path -LiteralPath $otherArp)) {
    throw "Wrong version or duplicate channel, expected $expected"
  }
  if (!(Test-Path -LiteralPath $exe) -or (Get-Content -LiteralPath $marker -Raw) -ne $exe) {
    throw "The Hub marker does not identify this installation"
  }
  $l = Join-Path ([Environment]::GetFolderPath('SendTo')) "$linkName.lnk"
  if (!(Test-Path -LiteralPath $l) -or $keyboard.CreateShortcut($l).TargetPath -ne $exe) {
    throw "Wrong SendTo identity for $linkName"
  }
  if ((Get-ItemProperty -LiteralPath "$menu\command").'(default)' -ne ('"{0}" --paste-here "%V\."' -f $exe)) {
    throw 'Explorer context menu changed unexpectedly'
  }
}
function Get-PreviewManifest ([string]$path) {
  $bytes = [IO.File]::ReadAllBytes($path)
  if ([Text.Encoding]::ASCII.GetString($bytes,($bytes.Length-8),6) -ne 'NATIVE' -or
      $bytes[-2] -ne 1 -or $bytes[-1] -ne 0) { throw 'Missing verified Preview envelope' }
  $offset = $bytes.Length-52
  $length = [BitConverter]::ToUInt32($bytes,($offset+8))
  $payload = [BitConverter]::ToUInt64($bytes,$offset)
  if ($length -lt 2 -or $length -gt 65536 -or ($payload+$length) -gt $offset) { throw 'Invalid Preview bounds' }
  $sha = [Security.Cryptography.SHA256]::Create()
  try {
    $actual = [Convert]::ToHexString($sha.ComputeHash($bytes,($offset-$payload-$length),($payload+$length)))
  } finally { $sha.Dispose() }
  if ($actual -ne [Convert]::ToHexString([byte[]]$bytes[($offset+12)..($offset+43)])) {
    throw 'The preview manifest and payload hash did not match'
  }
  [Text.Encoding]::UTF8.GetString($bytes,($offset-$length),$length) | ConvertFrom-Json
}
$channels = @(
  @{
    Name='Normal'; OldAsset='Flow-Setup-0.3.3-x64.exe'
    OldHash='7ba2386e423d87ffb7c4f827a4489baf58e3b141708491ecc19009ec3352ad2c'
    NewAsset='dist/Flow-Setup-0.3.4-x64.exe'
    Dir=(Join-Path $work 'обычный Flow нестандартная папка')
    OldArgs=''; NewArgs='/VERYSILENT /NORESTART'; Uninstall='unins000.exe'
    Key='native.Flow_is1'; Other='native.Flow.Preview_is1'; Link='Flow'; Menu='native.Flow'
  },
  @{
    Name='Preview'; OldAsset='Flow-Preview-Setup-0.3.3-x64.exe'
    OldHash='3c543cb5276d5f3fb1095f3dbc30cdbc4fec63302e8742bd0d08e9a6bdbd39c4'
    NewAsset='dist/packages/Flow-Preview-Setup-0.3.4-x64.exe'
    Dir=(Join-Path $env:LOCALAPPDATA 'Programs/native/Flow Preview')
    OldArgs='/silent'; NewArgs='/silent'; Uninstall='Uninstall.exe'
    Key='native.Flow.Preview_is1'; Other='native.Flow_is1'; Link='Flow Preview'; Menu='native.Flow.Preview'
  }
)

$results = @()
try {
  foreach ($channel in $channels) {
    $app = $null
    $name = $channel.Name
    $dir = [IO.Path]::GetFullPath($channel.Dir.Replace('/','\'))
    $exe = Join-Path $dir 'Flow.exe'
    $arp = Join-Path $rootArp $channel.Key
    $other = Join-Path $rootArp $channel.Other
    $menu = "HKCU:\Software\Classes\Directory\Background\shell\$($channel.Menu)"
    if ((Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath $arp) -or (Test-Path -LiteralPath $other)) {
      throw 'Expected isolated install identity'
    }
    $previous = Join-Path $work $channel.OldAsset
    Invoke-WebRequest "$published/$($channel.OldAsset)" -OutFile $previous
    if ((Get-FileHash -LiteralPath $previous).Hash -ne $channel.OldHash) { throw 'Public 0.3.3 SHA-256 mismatch' }
    $candidate = (Resolve-Path -LiteralPath $channel.NewAsset).Path
    $setupHash = (Get-FileHash -LiteralPath $candidate).Hash
    if ($name -eq 'Preview') {
      $p = Get-PreviewManifest $candidate
      if ($p.id -ne 'native.flow' -or $p.version -ne '0.3.4' -or
          $p.arp -ne $channel.Key -or $p.exe -ne 'Flow.exe') { throw 'Wrong Preview 0.3.4 envelope identity' }
      $oldArgs = $channel.OldArgs
    } else {
      $v = (Get-Item -LiteralPath $candidate).VersionInfo
      if ($v.FileVersion -ne '0.3.4.0' -or $v.ProductVersion -ne '0.3.4') {
        throw 'Wrong normal Setup 0.3.4 PE identity'
      }
      $oldArgs = '/VERYSILENT /NORESTART /DIR="{0}"' -f $dir
    }

    Invoke-VerifiedSetup $previous $oldArgs "public $name 0.3.3 install"
    Test-AppState $exe $arp $other $channel.Link $menu '0.3.3'
    $oldAppHash = (Get-FileHash -LiteralPath $exe).Hash
    $sentinel = Join-Path $dir 'qa-user-note.txt'
    "private fixture $name" | Set-Content -LiteralPath $sentinel
    $sentinelHash = (Get-FileHash -LiteralPath $sentinel).Hash

    $report = Join-Path $work "queue-$name.json"
    $env:FLOW_TEST_EXE = $exe
    $env:FLOW_TEST_CANCEL_HOLD = $report
    & ./target/release/examples/verify.exe
    if ($LASTEXITCODE) { throw 'The installed public Flow did not accept the transfer fixture' }
    Remove-Item Env:\FLOW_TEST_CANCEL_HOLD
    $hold = Get-Content -LiteralPath $report -Raw | ConvertFrom-Json
    Wait-Until { (Get-FlowJob $hold.status).bytes -ge 1024*1024 } 'old Flow staged real bytes'
    $app = Get-Process Flow | Where-Object Path -eq $exe | Select-Object -First 1
    if (!$app -or (!$app.CloseMainWindow()) -or (!$app.WaitForExit(12000))) { throw 'Could not stop the old app cooperatively' }
    Wait-Until { (Get-FlowJob $hold.status).state -eq 'paused' } 'old Flow saved the partial transfer'
    $base = Split-Path (Split-Path $hold.status)
    $queueData = Join-Path $base "jobs/$($hold.id).json"
    $speed = Join-Path $base 'speed.json'
    if ((Get-Content -LiteralPath $speed -Raw | ConvertFrom-Json) -ne 1) { throw 'Old app test speed was not set' }
    $before = [ordered]@{}
    foreach ($f in @($queueData,$hold.status,$speed,$sentinel,$core)) {
      $before[$f] = (Get-FileHash -LiteralPath $f).Hash
    }

    Invoke-VerifiedSetup $candidate $channel.NewArgs "$name 0.3.3 to 0.3.4"
    Test-AppState $exe $arp $other $channel.Link $menu '0.3.4'
    $v = (Get-Item -LiteralPath $exe).VersionInfo
    if (($v.FileVersion -ne '0.3.4') -or ($v.ProductVersion -ne '0.3.4') -or
        $v.OriginalFilename -ne 'Flow.exe' -or (Get-FileHash -LiteralPath $exe).Hash -ne $appHash -or $oldAppHash -eq $appHash) {
      throw "Wrong installed 0.3.4 Flow.exe in $name"
    }
    foreach ($f in $before.Keys) {
      if ((Get-FileHash -LiteralPath $f).Hash -ne $before[$f]) { throw "Upgrade changed preserved state: $(Split-Path $f -Leaf)" }
    }

    $app = Start-Process -FilePath $exe -ArgumentList '--show-queue' -PassThru
    Wait-Until { $app.Refresh(); $app.MainWindowHandle -and $app.MainWindowTitle -eq 'native. / Flow' } "$name upgraded app window"
    $root = [Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
    $null = $root.FindFirst([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    $wanted = "$($hold.id)-pause-resume"
    for ($i=0; $i -lt 20; $i++) {
      if ((Find-FocusedButton $app).Current.AutomationId -eq $wanted) { break }
      Send-FlowKey $app '{TAB}'
    }
    $resume = Find-FocusedButton $app
    if (!$resume -or $resume.Current.AutomationId -ne $wanted -or $resume.Current.Name -ne 'Возобновить передачу') {
      throw "The preserved paused transfer is not keyboard-reachable in $name"
    }
    Save-Queue $app "$name-resume"
    Send-FlowKey $app '{ENTER}'
    Wait-Until { (Get-FlowJob $hold.status).state -in @('running','done') } "$name continued through the upgraded GUI"
    $env:FLOW_TEST_VERIFY_HOLD = $report
    & ./target/release/examples/verify.exe
    if ($LASTEXITCODE) { throw "Resumed $name files did not match source bytes" }
    Remove-Item Env:\FLOW_TEST_VERIFY_HOLD

    if ((!$app.CloseMainWindow()) -or (!$app.WaitForExit(12000))) { throw "Could not close the upgraded $name app" }
    Invoke-VerifiedSetup (Join-Path $dir $channel.Uninstall) $channel.NewArgs "$name remove after test"
    if ((Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath $arp) -or (Test-Path -LiteralPath $menu) -or
        (Get-FileHash -LiteralPath $sentinel).Hash -ne $sentinelHash) {
      throw "$name cleanup failed or removed user content"
    }
    # The existing installers may leave the inert path marker. The missing
    # executable prevents discovery; do not score removal of this marker as a fix.
    $staleMarker = Test-Path -LiteralPath $marker
    if ($staleMarker) {
      if ((Get-Content -LiteralPath $marker -Raw) -ne $exe) { throw 'Cleanup touched a different component marker' }
      Remove-Item -LiteralPath $marker
    }
    $results += [ordered]@{
      channel=$name; before='0.3.3'; after='0.3.4'; old_setup_sha256=$channel.OldHash; new_setup_sha256=$setupHash
      old_app_sha256=$oldAppHash; installed_app_sha256=$appHash; arp=$channel.Key
      folder_preserved=$true; speed_preferences_marker_and_queue_preserved=$true
      resumed_through_gui=$true; resumed_files_equal=$true; app_removed=$true; inert_marker_left=$staleMarker
    }
    [ordered]@{ workflow_sha=$env:GITHUB_SHA; shared_core_sha256=$coreHash; cases=$results } |
      ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $out.FullName 'result.json') -Encoding utf8NoBOM
    Write-Host "$name confirmed: public 0.3.3 to candidate 0.3.4, retained the queue/settings and finished the same copy through keyboard GUI."
  }
} finally {
  if ($app -and !$app.HasExited -and $app.Path -eq $exe) {
    [void]$app.CloseMainWindow(); [void]$app.WaitForExit(9000)
  }
  Remove-Item Env:\FLOW_TEST_CANCEL_HOLD,Env:\FLOW_TEST_VERIFY_HOLD,Env:\FLOW_TEST_EXE -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $core -ErrorAction SilentlyContinue
}
