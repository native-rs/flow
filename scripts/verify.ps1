$ErrorActionPreference = 'Stop'
if ($env:GITHUB_REPOSITORY -ne 'native-rs/flow' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
  throw 'This UI fixture installs software, sends real keys and cancels a test transfer. Run it on the isolated hosted Flow runner.'
}
$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (!(Test-Path $iscc)) { choco install innosetup -y --no-progress }
& $iscc setup.iss
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$dir = "$env:RUNNER_TEMP\native Flow проба"
$version = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
$setup = Get-Item "dist/Flow-Setup-$version-x64.exe"
$sendTo = Join-Path ([Environment]::GetFolderPath('SendTo')) 'Flow.lnk'
$menu = 'HKCU:\Software\Classes\Directory\Background\shell\native.Flow\command'
function Install-Flow {
  $p = Start-Process $setup.FullName -ArgumentList ('/VERYSILENT /NORESTART /DIR="{0}"' -f $dir) -PassThru -Wait
  if ($p.ExitCode -or !(Test-Path "$dir\Flow.exe")) { throw 'installation failed' }
  if (!(Test-Path $sendTo) -or !(Test-Path $menu)) { throw 'Explorer integration not installed' }
  if ((Get-Content "$env:LOCALAPPDATA\native\components\native.flow.path" -Raw) -ne "$dir\Flow.exe") {throw 'registration failed'}
}
Install-Flow
Set-Content "$dir\user.txt" keep
Install-Flow
$env:FLOW_TEST_EXE="$dir\Flow.exe"
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$keyboard = New-Object -ComObject WScript.Shell
Add-Type @'
    using System.Runtime.InteropServices;
    public class FlowShot {
      [StructLayout(LayoutKind.Sequential)] public struct Box { public int l,t,r,b; }
      [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr w, out Box rect);
      [DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr w);
      [DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
      [DllImport("user32.dll")] public static extern bool GetClientRect(System.IntPtr w, out Box rect);
      [DllImport("user32.dll")] public static extern uint GetDpiForWindow(System.IntPtr w);
      [DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr w);
      [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr w, int cmd);
      [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
      [DllImport("user32.dll")] public static extern bool ClientToScreen(System.IntPtr w, ref Point p);
      [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, System.UIntPtr extra);
      [StructLayout(LayoutKind.Sequential)] public struct Point { public int x,y; }
    }
'@
function Save-Window($app,$name){
    $app.Refresh()
    if (!$app.Responding -or ($app.MainWindowHandle -eq [IntPtr]::Zero) -or $app.MainWindowTitle -ne 'native. / Flow'){throw "window not available"}
    [void][FlowShot]::SetForegroundWindow($app.MainWindowHandle)
    Start-Sleep 1
    $rect = New-Object FlowShot+Box
    [void][FlowShot]::GetWindowRect($app.MainWindowHandle,[ref]$rect)
    $im=New-Object Drawing.Bitmap(($rect.r-$rect.l),($rect.b-$rect.t))
    $g=[Drawing.Graphics]::FromImage($im)
    $g.CopyFromScreen($rect.l,$rect.t,0,0,$im.Size)
    $im.Save("$pwd\$name.png",[Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose()
    $im.Dispose()
}

function Assert-MeterPixels([string]$file,[int]$r,[int]$g,[int]$b) {
    $bmp=[Drawing.Bitmap]::new((Resolve-Path $file).Path)
    try {
        $hits=0
        for ($y=0; $y -lt $bmp.Height; $y++) {
            for ($x=0; $x -lt $bmp.Width; $x+=2) {
                $c=$bmp.GetPixel($x,$y)
                if ([Math]::Abs($c.R-$r) -le 2 -and [Math]::Abs($c.G-$g) -le 2 -and [Math]::Abs($c.B-$b) -le 2) { $hits++ }
            }
        }
        if ($hits -lt 12) {throw "No rendered meter in expected accent on $file (found $hits samples)"}
    } finally { $bmp.Dispose() }
}
function Wait-Until($check, [string]$why, [int]$seconds = 10) {
  $end = [DateTime]::UtcNow.AddSeconds($seconds)
  do {
    if (& $check) { return }
    Start-Sleep -Milliseconds 100
  } while ([DateTime]::UtcNow -lt $end)
  throw "Timed out: $why"
}
function Get-FlowWindow {
  return Get-Process Flow -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $env:FLOW_TEST_EXE -and $_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1
}
function Client-Height ($app) {
  $rect = New-Object FlowShot+Box
  $app.Refresh()
  if (!$app.MainWindowHandle -or ![FlowShot]::GetClientRect($app.MainWindowHandle,[ref]$rect)) { return 0 }
  $dpi = [FlowShot]::GetDpiForWindow($app.MainWindowHandle)
  if (!$dpi) { return 0 }
  return ($rect.b - $rect.t) * 96.0 / $dpi
}
function Wait-Layout ($app, [int]$target, [string]$step = "window layout") {
  Wait-Until { [math]::Abs((Client-Height $app) - $target) -le 15 } "$step; expected height $target"
}
function Click-InWindow ($app, [double]$x, [double]$y) {
  $app.Refresh()
  $hwnd = $app.MainWindowHandle
  if (!$hwnd) { throw 'No Flow window to click' }
  [void][FlowShot]::SetForegroundWindow($hwnd)
  $dpi = [FlowShot]::GetDpiForWindow($hwnd)
  $pt = New-Object FlowShot+Point
  $pt.x = [int]($x * $dpi / 96.0)
  $pt.y = [int]($y * $dpi / 96.0)
  if (![FlowShot]::ClientToScreen($hwnd,[ref]$pt)) { throw 'Cannot find Flow button' }
  [void][FlowShot]::SetCursorPos($pt.x,$pt.y)
  [FlowShot]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
  [FlowShot]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}
function Send-FlowKey ($app, [string]$key) {
  $app.Refresh()
  [void]$keyboard.AppActivate($app.Id)
  Wait-Until { [FlowShot]::GetForegroundWindow() -eq $app.MainWindowHandle } 'Flow keyboard foreground'
  $keyboard.SendKeys($key)
  Start-Sleep -Milliseconds 160
}
function Focused-FlowButton ($app) {
  try {
    $e = [Windows.Automation.AutomationElement]::FocusedElement
    if ($e.Current.ProcessId -eq $app.Id -and
        $e.Current.ControlType -eq [Windows.Automation.ControlType]::Button) { return $e }
  } catch [Windows.Automation.ElementNotAvailableException] { return $null }
}
function Expect-Focus ($app, [string]$id, [string]$label = '') {
  Wait-Until {
    $e = Focused-FlowButton $app
    $e -and $e.Current.AutomationId -eq $id -and (!$label -or $e.Current.Name -eq $label)
  } "focus on $id / $label (was $((Focused-FlowButton $app).Current.AutomationId))"
}
function Tab-To ($app, [string]$id, [string]$label) {
  for ($i=0; $i -lt 20; $i++) {
    if ((Focused-FlowButton $app).Current.AutomationId -eq $id) {
      Expect-Focus $app $id $label
      return
    }
    Send-FlowKey $app '{TAB}'
  }
  throw "Missing keyboard tab stop: $id"
}
function Expect-Ring ($app, [string]$id, [int]$ink) {
  Wait-Until {
    $e = Focused-FlowButton $app
    if (!$e -or $e.Current.AutomationId -ne $id) { return $false }
    $r = $e.Current.BoundingRectangle
    if ($r.IsEmpty -or $r.Width -lt 10 -or $r.Height -lt 10) { return $false }
    $im = New-Object Drawing.Bitmap(3,8)
    $g = [Drawing.Graphics]::FromImage($im)
    try {
      $g.CopyFromScreen([int]$r.Left,[int]($r.Top+($r.Height/2)-4),0,0,$im.Size)
      $hits = 0
      for ($x=0; $x -lt 3; $x++) {
        for ($y=0; $y -lt 8; $y++) {
          $px = $im.GetPixel($x,$y)
          if ([math]::Abs($px.R-$ink) -le 3 -and [math]::Abs($px.G-$ink) -le 3 -and [math]::Abs($px.B-$ink) -le 3) { $hits++ }
        }
      }
      return $hits -ge 8
    } finally { $g.Dispose(); $im.Dispose() }
  } "keyboard focus ring on $id"
}
function Read-Snapshot ([string]$path) {
  $file=$null
  $reader=$null
  try {
    $file=[IO.File]::Open($path,[IO.FileMode]::Open,[IO.FileAccess]::Read,([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
    $reader=[IO.StreamReader]::new($file)
    return ($reader.ReadToEnd() | ConvertFrom-Json)
  } catch { return $null }
  finally { if ($reader) {$reader.Dispose()}; if ($file) {$file.Dispose()} }
}
function Read-Progress { return Read-Snapshot $hold.status }
function Wait-State ([string]$state) {
  $end=[DateTime]::UtcNow.AddSeconds(10)
  do {
    $last=Read-Progress
    if ($last.state -eq $state) {return}
    Start-Sleep -Milliseconds 100
  } while ([DateTime]::UtcNow -lt $end)
  $root=Split-Path (Split-Path $hold.status)
  $job=Read-Snapshot (Join-Path $root "jobs/$($hold.id).json")
  $processes=@(Get-Process Flow -ErrorAction SilentlyContinue | ForEach-Object {"$($_.Id):$($_.MainWindowHandle)"})
  throw "Timed out waiting for $state; public=$($last.state) ($($last.message)), job=$($job.state) ($($job.message)) cursor=$($job.cursor), Flow pid:hwnd=$($processes -join ',')"
}
$core = Join-Path $env:LOCALAPPDATA 'native/core/settings.v1.json'
$look = Join-Path (Split-Path $core) 'look.v1.txt'
if (Test-Path -LiteralPath $look) { throw 'Expected no saved appearance in the disposable fixture' }
if (Test-Path -LiteralPath $core) { throw 'Expected a fresh hosted Flow test profile' }
New-Item -ItemType Directory -Force (Split-Path $core) | Out-Null
'{"schema":1,"shared":{"theme":"light","notifications":true},"shortcuts":{}}' | Set-Content -LiteralPath $core -Encoding utf8NoBOM
$failedFixture=$false
try {
  $env:FLOW_TEST_HOLD = "$env:RUNNER_TEMP/flow-ui-job.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE) { throw 'integration failed' }
  $hold = Get-Content -LiteralPath $env:FLOW_TEST_HOLD -Raw | ConvertFrom-Json
  Remove-Item Env:\FLOW_TEST_HOLD
  Wait-Until {Get-FlowWindow} 'Flow initial window'
  $app = Get-FlowWindow
  if (!$app) { throw 'Flow exited' }
  $originalId = $app.Id

  Wait-Layout $app 231
  Wait-State 'running'
  # Initialize UIA without invoking buttons, then exercise the installed Flow by real keys.
  $windowElement = [Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
  $null = $windowElement.FindFirst([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
  [void][FlowShot]::SetCursorPos(4,4)
  New-Item -ItemType Directory -Force frames | Out-Null
  Save-Window $app 'compact-running'
  Assert-MeterPixels 'compact-running.png' 31 107 69
  $toggleId = "$($hold.id)-pause-resume"
  $cancelId = "$($hold.id)-cancel"
  Send-FlowKey $app '{TAB}'
  Expect-Focus $app $toggleId 'Приостановить передачу'
  Expect-Ring $app $toggleId 61
  Save-Window $app 'frames/keyboard-light-pause'
  Send-FlowKey $app ' '
  Wait-State 'paused'
  Expect-Focus $app $toggleId 'Возобновить передачу'
  $pausedBytes = (Read-Progress).bytes
  Start-Sleep -Milliseconds 600
  if ((Read-Progress).bytes -ne $pausedBytes) { throw 'bytes changed while paused' }

  Send-FlowKey $app '{TAB}'
  Expect-Focus $app $cancelId 'Остановить передачу…'
  Send-FlowKey $app '{ENTER}'
  Wait-Layout $app 248
  Wait-State 'paused'
  Expect-Focus $app 'cancel-back' 'Назад'
  Save-Window $app 'frames/keyboard-safe-confirmation'
  # Enter on opening activates only the safe way out. Esc must also restore the opener.
  Send-FlowKey $app '{ENTER}'
  Wait-Layout $app 231
  Expect-Focus $app $cancelId 'Остановить передачу…'
  Send-FlowKey $app ' '
  Wait-Layout $app 248
  Send-FlowKey $app '{ESC}'
  Wait-Layout $app 231
  Expect-Focus $app $cancelId 'Остановить передачу…'
  Wait-State 'paused'

  Send-FlowKey $app '+{TAB}'
  Expect-Focus $app $toggleId 'Возобновить передачу'
  Send-FlowKey $app '{ENTER}'
  Wait-State 'running'
  Expect-Focus $app $toggleId 'Приостановить передачу'
  Send-FlowKey $app '{TAB}'
  Send-FlowKey $app '{TAB}'
  Expect-Focus $app 'details' 'Показать график скорости'
  Send-FlowKey $app ' '
  Wait-Layout $app 394
  Expect-Focus $app 'details' 'Свернуть график скорости'
  Save-Window $app 'frames/001-details'
  Send-FlowKey $app '+{TAB}'
  Send-FlowKey $app '+{TAB}'
  Expect-Focus $app $toggleId 'Приостановить передачу'
  Send-FlowKey $app ' '
  Wait-State 'paused'
  Save-Window $app 'frames/002-paused'
  Send-FlowKey $app '{ENTER}'
  Wait-State 'running'

  # Minimize and close both leave the running transfer alive; close removes the window.
  [void][FlowShot]::ShowWindow($app.MainWindowHandle,6)
  Wait-Until { [FlowShot]::IsIconic($app.MainWindowHandle) } 'minimize'
  $before = (Read-Progress).bytes
  Wait-Until { (Read-Progress).bytes -gt $before } 'progress while minimized'
  [void][FlowShot]::ShowWindow($app.MainWindowHandle,9)
  Wait-Layout $app 394
  $background = $app
  if (!$app.CloseMainWindow()) { throw 'Flow window ignored close' }
  Wait-Until { $background.Refresh(); $background.MainWindowHandle -eq [IntPtr]::Zero } 'closed Flow window'
  $before = (Read-Progress).bytes
  Wait-Until { (Read-Progress).state -eq 'running' -and (Read-Progress).bytes -gt $before } 'progress with no Flow window'
  if (Get-FlowWindow) { throw 'a hidden copy unexpectedly opened a window' }

  # Use Hub's shared file format. Flow only consumes its own accent.
  @('accent.flow=teal','accent.clip=orange') | Set-Content -Encoding utf8NoBOM -LiteralPath $look
  # Cold activation opens the queue; a second activation brings back that same process and queue.
  $app = Start-Process -FilePath $env:FLOW_TEST_EXE -ArgumentList '--show-queue' -PassThru
  Wait-Layout $app 546 'cold --show-queue'
  Save-Window $app 'frames/003-queue-cold'
  Click-InWindow $app 521 61
  Wait-Layout $app 231
  $show = Start-Process -FilePath $env:FLOW_TEST_EXE -ArgumentList '--show-queue' -PassThru
  if (!$show.WaitForExit(9000) -or $show.ExitCode) { throw 'queue activation failed' }
  $instances = @(Get-Process Flow | Where-Object { $_.Path -eq $env:FLOW_TEST_EXE -and $_.MainWindowHandle -ne [IntPtr]::Zero })
  if ($instances.Count -ne 1 -or $instances[0].Id -ne $app.Id -or $app.Id -eq $originalId) { throw 'expected a single restarted Flow window' }
  Wait-Layout $app 546 'warm --show-queue'
  Save-Window $app 'frames/004-queue-warm'
  Click-InWindow $app 521 61
  Wait-Layout $app 231
  Save-Window $app 'frames/005-reopened-teal'
  Assert-MeterPixels 'frames/005-reopened-teal.png' 14 107 107
  # Reopened controls talk to the original worker, rather than a second transfer.
  Wait-State 'running'
  Tab-To $app $toggleId 'Приостановить передачу'
  Send-FlowKey $app ' '
  Wait-State 'paused'
  Expect-Focus $app $toggleId 'Возобновить передачу'
  Send-FlowKey $app '{ENTER}'
  Wait-State 'running'
  $env:FLOW_TEST_VERIFY_HOLD = "$env:RUNNER_TEMP/flow-ui-job.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE) { throw 'the resumed copy did not match the source' }
  Remove-Item Env:\FLOW_TEST_VERIFY_HOLD
  if (!$background.WaitForExit(9000)) { throw 'finished background worker remained resident' }
  Save-Window $app 'desktop'
  # The focused transport button no longer exists after completion. Keyboard
  # shortcuts still have to reach the window rather than a stale focus target.
  Wait-Layout $app 231 'completed transfer returned to compact view'
  for ($toggle = 0; $toggle -lt 3; $toggle++) {
    Send-FlowKey $app '^q'
    Wait-Layout $app 546 'Ctrl+Q reached the window after transfer completion'
    Send-FlowKey $app '^q'
    Wait-Layout $app 231 'Ctrl+Q returned to the completed transfer'
  }

  # Explicit destructive confirmation, only for a newly created local test job.
  '{"schema":1,"shared":{"theme":"dark","notifications":true},"shortcuts":{}}' | Set-Content -LiteralPath $core -Encoding utf8NoBOM
  $env:FLOW_TEST_CANCEL_HOLD = "$env:RUNNER_TEMP/flow-cancel-ui-job.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE) { throw 'cancel fixture failed' }
  $hold = Get-Content -LiteralPath $env:FLOW_TEST_CANCEL_HOLD -Raw | ConvertFrom-Json
  Remove-Item Env:\FLOW_TEST_CANCEL_HOLD
  Wait-State 'running'
  Wait-Until { Get-ChildItem -LiteralPath $hold.target -File -ErrorAction SilentlyContinue |
    Where-Object Length -eq 2097152 | Select-Object -First 1 } 'a completed file in the cancel fixture'
  $copied = Get-ChildItem -LiteralPath $hold.target -File |
    Where-Object Length -eq 2097152 | Select-Object -First 1
  $hash = (Get-FileHash -LiteralPath (Join-Path $hold.source $copied.Name)).Hash
  $show = Start-Process -FilePath $env:FLOW_TEST_EXE -ArgumentList '--show-queue' -PassThru
  if (!$show.WaitForExit(9000) -or $show.ExitCode) { throw 'cancel fixture: queue activation failed' }
  Wait-Layout $app 546 'cancel fixture: activate queue'
  Tab-To $app "$($hold.id)-pause-resume" 'Приостановить передачу'
  Send-FlowKey $app ' '
  Wait-State 'paused'
  Expect-Focus $app "$($hold.id)-pause-resume" 'Возобновить передачу'
  Send-FlowKey $app '{TAB}'
  Expect-Focus $app "$($hold.id)-cancel" 'Остановить передачу…'
  Expect-Ring $app "$($hold.id)-cancel" 200
  Save-Window $app 'frames/keyboard-dark-queue'
  Send-FlowKey $app '{ENTER}'
  Wait-Layout $app 248
  Expect-Focus $app 'cancel-back' 'Назад'
  Send-FlowKey $app '+{TAB}'
  Expect-Focus $app 'stop' 'Остановить'
  Save-Window $app 'frames/keyboard-dark-stop'
  Send-FlowKey $app '{ENTER}'
  Wait-State 'cancelled'
  if ((Get-FileHash -LiteralPath $copied.FullName).Hash -ne $hash) { throw 'Cancel altered a completed file' }
  if ((Get-ChildItem -LiteralPath $hold.target -File).Count -ge 16) { throw 'The fixture completed before cancellation' }
  if (Get-ChildItem -LiteralPath $hold.target -Force -Directory -Filter '.flow-*') { throw 'Cancel left an incomplete staging folder' }
  Remove-Item -LiteralPath (Split-Path $hold.source) -Recurse
  # Full transfer, no reopen at all: externally submitted fixture, real close,
  # byte-for-byte result and idle process exit. No Hub or Shell is required.
  $env:FLOW_TEST_CANCEL_HOLD = "$env:RUNNER_TEMP/flow-hidden-completion.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE) { throw 'hidden-completion fixture failed' }
  $hold = Get-Content -LiteralPath $env:FLOW_TEST_CANCEL_HOLD -Raw | ConvertFrom-Json
  Remove-Item Env:\FLOW_TEST_CANCEL_HOLD
  Wait-State 'running'
  if (!$app.CloseMainWindow()) { throw 'could not close for hidden completion' }
  Wait-Until { $app.Refresh(); $app.MainWindowHandle -eq [IntPtr]::Zero } 'no window while completing'
  $env:FLOW_TEST_VERIFY_HOLD = "$env:RUNNER_TEMP/flow-hidden-completion.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE -or !$app.WaitForExit(9000)) { throw 'headless completion or idle exit failed' }
  Remove-Item Env:\FLOW_TEST_VERIFY_HOLD
  Write-Host 'Keyboard/UIA: light pause/Space, focused Enter resume, reverse Tab, safe default/Esc restore, graph, dark queue cancellation, completed SHA verified.'
} catch {
  $failedFixture=$true
  Write-Host ("Desktop check failed: {0} at {1}" -f $_.Exception.Message,$_.ScriptStackTrace)
  throw
} finally {
  Remove-Item -LiteralPath $look,$core -ErrorAction SilentlyContinue
  @((Get-Process Flow -ErrorAction SilentlyContinue) | Where-Object { $_.Path -eq $env:FLOW_TEST_EXE }) | ForEach-Object {
     # Only this disposable fixture owns the EXE. Do not mask a real assertion with cleanup timeout.
     if ($failedFixture) { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
     else { [void]$_.CloseMainWindow(); if (!$_.WaitForExit(9000)) {throw "Flow stayed resident after idle completion"} }
  }
}
$p=Start-Process "$dir\unins000.exe" -ArgumentList '/VERYSILENT /NORESTART' -PassThru -Wait
if ($p.ExitCode -or (Test-Path "$dir\Flow.exe") -or !(Test-Path "$dir\user.txt")) {throw 'uninstall failed'}
if ((Test-Path $sendTo) -or (Test-Path $menu)) { throw 'Explorer integrations remained' }
(Get-FileHash $setup.FullName).Hash | Set-Content dist/SHA256.txt
