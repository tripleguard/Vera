param(
    [Parameter(Mandatory)] [int] $ProcessId,
    [Parameter(Mandatory)] [ValidateSet('offline','ready','autostart','send','select','audio','version')] [string] $Action,
    [string] $Text,
    [int] $ReadyWaitSeconds = 75
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$owner = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
$trueCondition = [System.Windows.Automation.Condition]::TrueCondition

function Find-Window([string] $Name) {
    $root.FindAll([System.Windows.Automation.TreeScope]::Children, $owner) |
        Where-Object { $_.Current.Name -eq $Name } | Select-Object -First 1
}

function Find-Control($Container, [string] $Name, [string] $Type) {
    if (!$Container) { return }
    try {
        $Container.FindAll([System.Windows.Automation.TreeScope]::Descendants, $trueCondition) |
            Where-Object { $_.Current.Name -like $Name -and (!$Type -or $_.Current.ControlType.ProgrammaticName -eq $Type) } |
            Select-Object -First 1
    } catch [System.Windows.Automation.ElementNotAvailableException] { return }
}

function Await-Control([scriptblock] $Lookup, [string] $Context, [int] $Seconds = 20) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    do {
        if (!(Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { throw 'Vera terminated' }
        $found = & $Lookup
        if ($found) { return $found }
        Start-Sleep -Milliseconds 250
    } while ((Get-Date) -lt $deadline)
    $windows = @($root.FindAll([System.Windows.Automation.TreeScope]::Children, $owner) | ForEach-Object { $_.Current.Name })
    $chat = Find-Window 'Vera'
    $controls = if ($chat) {
        $chat.FindAll([System.Windows.Automation.TreeScope]::Descendants, $trueCondition) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ } | Select-Object -First 64
    }
    throw "Not found: $Context. Windows: $($windows -join ', '). Controls: $($controls -join ' | ')"
}

function Invoke-Control($Control) {
    $Control.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

if ($Action -eq 'autostart') {
    $null = Await-Control { Find-Window 'Vera Widget' } 'widget'
    if (Find-Window 'Vera') { throw 'Autostart opened the chat' }
    return
}

$window = Await-Control { Find-Window 'Vera' } 'chat window'
switch ($Action) {
    'offline' {
        $null = Await-Control { Find-Control $window '*llama-server.exe*' 'ControlType.Text' } 'local runtime status'
        $null = Await-Control { Find-Control $window '*RUST*' 'ControlType.Text' } 'Rust status'
    }
    'ready' {
        $null = Await-Control { Find-Control $window '*Чат готов*' 'ControlType.Text' } 'model readiness' $ReadyWaitSeconds
    }
    'version' {
        $null = Await-Control { Find-Control $window "*$Text*" } 'release version'
    }
    'send' {
        $inputBox = Await-Control { Find-Control $window 'Сообщение' 'ControlType.ComboBox' } 'composer' 75
        $inputBox.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Text)
        $shell = New-Object -ComObject WScript.Shell
        $null = $shell.AppActivate($ProcessId)
        $inputBox.SetFocus()
        if (!$inputBox.Current.HasKeyboardFocus) { throw 'The test composer could not receive focus' }
        $shell.SendKeys('{ENTER}')
    }
    'select' {
        Invoke-Control (Await-Control { Find-Control $window "$Text*" 'ControlType.Button' } 'session button')
    }
    'audio' {
        Invoke-Control (Await-Control { Find-Control $window 'Настройки' 'ControlType.Button' } 'settings')
        Invoke-Control (Await-Control { Find-Control $window 'Голос' 'ControlType.Button' } 'voice section')
        Invoke-Control (Await-Control { Find-Control $window 'Проверить микрофон' 'ControlType.Button' } 'input probe')
        $null = Await-Control {
            $ok = Find-Control $window '*Микрофон работает*' 'ControlType.Text'
            if ($ok) { $ok } else { Find-Control $window '*Сигнал не обнаружен*' 'ControlType.Text' }
        } 'microphone response'
        Invoke-Control (Await-Control { Find-Control $window 'Проверить звук' 'ControlType.Button' } 'output probe')
        $null = Await-Control { Find-Control $window '*Тестовая фраза отправлена*' 'ControlType.Text' } 'speaker response' 30
    }
}
