param([ValidateSet("released", "candidate")][string]$Build)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_REPOSITORY -ne 'native-rs/flow' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or
    [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
  throw 'Requires the isolated hosted Windows desktop in STA mode'
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System.Runtime.InteropServices;
public class FlowStandalone {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr hwnd);
  [DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, System.UIntPtr extra);
}
'@
function Await($condition, [string]$why, [int]$seconds = 14) {
  $until = [DateTime]::UtcNow.AddSeconds($seconds)
  do {
    if (& $condition) { return }
    Start-Sleep -Milliseconds 100
  } while ([DateTime]::UtcNow -lt $until)
  throw "Timed out: $why"
}

$fixture = Join-Path $env:RUNNER_TEMP 'flow-standalone-draft'
$dest = Join-Path $fixture 'Папка назначения'
$src = Join-Path $fixture 'Выбрано в проводнике.txt'
$out = Join-Path $dest (Split-Path -Leaf $src)
$state = Join-Path $env:LOCALAPPDATA 'native\Flow'
$components = Join-Path $env:LOCALAPPDATA 'native\components'
if ((Test-Path $fixture) -or (Test-Path $state) -or
    (Test-Path (Join-Path $components 'native.path.path')) -or
    (Test-Path (Join-Path $components 'native.shell.path')) -or
    (Get-Process Shell,NativeShell,Hub -ErrorAction SilentlyContinue)) {
  throw 'Expected no prior transfers, Shell, Hub or Path'
}
New-Item -ItemType Directory -Path $fixture,$dest | Out-Null
Set-Content -LiteralPath $src -Value 'standalone Flow: user confirms first' -Encoding utf8NoBOM
$srcHash = (Get-FileHash -LiteralPath $src).Hash
$dir = Join-Path $env:LOCALAPPDATA 'Programs\native\Flow'
$exe = Join-Path $dir 'Flow.exe'
if (Test-Path $dir) { throw 'Expected a clean installation' }
if ($Build -eq 'released') {
  $setup = Join-Path $fixture 'Flow-Setup-0.3.5-x64.exe'
  Invoke-WebRequest 'https://github.com/native-rs/flow/releases/download/v0.3.5/Flow-Setup-0.3.5-x64.exe' -OutFile $setup
  if ((Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant() -ne
      '9f7ed6cb7732208442e45754f13cd592ad52acf5207b560c4e1167a52ed84623') {
    throw 'The downloaded Flow 0.3.5 sample did not match the shipped bytes'
  }
} else {
  $setup = (Get-Item 'candidate/Flow-Setup-*-x64.exe').FullName
}
$inst = Start-Process -FilePath $setup -ArgumentList '/VERYSILENT /NORESTART' -PassThru -Wait
if ($inst.ExitCode -or !(Test-Path $exe)) { throw 'Flow installation failed' }
$menu = Get-ItemPropertyValue 'HKCU:\Software\Classes\Directory\Background\shell\native.Flow\command' '(default)'
$expectedMenu = '"{0}" --paste-here "%V\."' -f $exe
if ($menu -cne $expectedMenu) { throw "Unexpected Explorer menu command: $menu" }
$startLink = Join-Path ([Environment]::GetFolderPath('Programs')) 'native.\Flow.lnk'
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($startLink)
if ($link.TargetPath -ne $exe -or $link.Arguments) { throw 'Unexpected Start menu launcher' }

function Find-Button($app, [string]$name) {
  try {
    $app.Refresh()
    if (!$app.MainWindowHandle -or $app.MainWindowTitle -ne 'native. / Flow') { return }
    $window = [Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
    $filter = [Windows.Automation.PropertyCondition]::new(
      [Windows.Automation.AutomationElement]::AutomationIdProperty, $name)
    return $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $filter)
  } catch [Windows.Automation.ElementNotAvailableException] { return }
}
function Click-Button($app, [string]$name) {
  (New-Object -ComObject WScript.Shell).AppActivate($app.Id) | Out-Null
  Await { [FlowStandalone]::GetForegroundWindow() -eq $app.MainWindowHandle } 'Flow in foreground'
  $button = Find-Button $app $name
  if (!$button) { throw "Button not found: $name" }
  $r = $button.Current.BoundingRectangle
  if ($r.IsEmpty -or $r.Width -lt 10 -or $r.Height -lt 10) { throw "Button hidden: $name" }
  [void][FlowStandalone]::SetCursorPos([int]($r.X + $r.Width/2),[int]($r.Y + $r.Height/2))
  [FlowStandalone]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
  [FlowStandalone]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}
function Open-Draft {
  $paths = [System.Collections.Specialized.StringCollection]::new()
  [void]$paths.Add($src)
  [Windows.Forms.Clipboard]::SetFileDropList($paths)
  # Substitute the current Explorer folder into the exact installed verb.
  $cmd = $menu.Replace('%V', $dest)
  $args = $cmd.Substring($exe.Length + 3)
  $app = Start-Process -FilePath $exe -ArgumentList $args -PassThru
  Await { Find-Button $app 'copy' } 'real draft from Explorer clipboard and verb'
  return $app
}
function Open-FromStart {
  Start-Process -FilePath $startLink
  Await {
    Get-Process Flow -ErrorAction SilentlyContinue |
      Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -ne 0 }
  } 'start menu launches installed Flow'
  return Get-Process Flow | Where-Object Path -eq $exe | Select-Object -First 1
}
function Close-Flow($app) {
  if (!$app.CloseMainWindow() -or !$app.WaitForExit(9000)) { throw 'Flow failed to close' }
}
function Current-Offers {
  Get-ChildItem -LiteralPath (Join-Path $state 'inbox') -Filter '*.json' -ErrorAction SilentlyContinue
}
function Current-Jobs {
  Get-ChildItem -LiteralPath (Join-Path $state 'jobs') -Filter '*.json' -ErrorAction SilentlyContinue
}

try {
  $app = Open-Draft
  if ((Test-Path $out) -or @(Current-Jobs).Count) { throw 'Explorer started transfer without approval' }
  $offersBefore = @(Current-Offers)
  Close-Flow $app
  $app = Open-FromStart
  if ($Build -eq 'released') {
    Await { $app.Refresh(); $app.MainWindowHandle -and $app.Responding } 'reopen published installer'
    Start-Sleep -Milliseconds 900
    if ($offersBefore.Count -ne 0 -or (Find-Button $app 'copy') -or (Test-Path $out) -or @(Current-Jobs).Count) {
      throw 'Expected to reproduce loss of an unconfirmed draft in released 0.3.5'
    }
    Write-Host 'Published 0.3.5: Explorer successfully offered a draft; simply closing Flow erased it.'
    return
  }
  if ($offersBefore.Count -ne 1) { throw 'Expected one stored inbox receipt' }
  $receipt = Get-Content -Raw -LiteralPath $offersBefore[0].FullName | ConvertFrom-Json
  Await { Find-Button $app 'copy' } 'the unconfirmed draft reappears on reopening via Start'
  if (!(Test-Path -LiteralPath $offersBefore[0].FullName) -or (Test-Path $out) -or @(Current-Jobs).Count) {
    throw 'Reopen changed the pending selection or started work before approval'
  }
  Click-Button $app 'copy'
  $jobFile = Join-Path $state "jobs\$($receipt.id).json"
  Await {
    try { (Get-Content -LiteralPath $jobFile -Raw | ConvertFrom-Json).state -eq 'done' }
    catch { $false }
  } 'exactly the confirmed draft completed'
  if ((Get-FileHash -LiteralPath $out).Hash -ne $srcHash -or
      (Get-FileHash -LiteralPath $src).Hash -ne $srcHash -or
      @(Current-Jobs).Count -ne 1 -or @(Current-Offers).Count -ne 0) {
    throw 'The installed Flow copied different data, duplicated the job, or did not close the draft'
  }
  Close-Flow $app
  $app = Open-Draft
  Click-Button $app 'reset'
  Await { @(Current-Offers).Count -eq 0 } 'explicit reset discards the next draft'
  if (@(Current-Jobs).Count -ne 1) { throw 'Reset affected already finished work' }
  Close-Flow $app
  $app = Open-FromStart
  Await { $app.Refresh(); $app.MainWindowHandle -and $app.Responding } 'reopen after explicit discard'
  Start-Sleep -Milliseconds 900
  if ((Find-Button $app 'copy') -or @(Current-Offers).Count) { throw 'A completed or discarded draft reappeared' }
  Write-Host "Candidate: Explorer draft reopened before consent, one verified copy $srcHash, no duplicate; explicit reset stayed discarded."
} finally {
  [Windows.Forms.Clipboard]::Clear()
  Get-Process Flow -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | ForEach-Object {
    Close-Flow $_
  }
  $uninstall = Start-Process (Join-Path $dir 'unins000.exe') -ArgumentList '/VERYSILENT /NORESTART' -PassThru -Wait
  if ($uninstall.ExitCode) { throw 'Flow failed to uninstall' }
}
