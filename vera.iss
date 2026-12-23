; ============================================================
;  Vera — Установщик (Inno Setup 6)
;  Русскоязычный установщик голосового ассистента
; ============================================================

  #define MyAppName "Vera"
  #define StagingDir "build\rust-release\app"
  #define VoiceDir "build\rust-release"
  #define MyAppVersion "1.1.3"
#define MyAppPublisher "TripleGuard"
#define MyAppURL "https://github.com/tripleguard/Vera"
#define MyAppExeName "Vera.exe"

[Setup]
AppId={{A7E3F1B2-4C5D-6E7F-8A9B-0C1D2E3F4A5B}
DefaultDirName={localappdata}\{#MyAppName}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultGroupName={#MyAppName}
LicenseFile=LICENSE
OutputDir=build\installer
OutputBaseFilename=Vera-Setup-{#MyAppVersion}
SetupIconFile=vera.ico
; The old uninstall log deletes every file in the application root, including user models.
UninstallLogMode=overwrite
Compression=lzma2/normal
SolidCompression=no
WizardStyle=modern
PrivilegesRequired=lowest
ArchitecturesInstallIn64BitMode=x64compatible
ArchitecturesAllowed=x64compatible
UninstallDisplayIcon={app}\vera.ico
UninstallDisplayName={#MyAppName}
MinVersion=10.0.17763
DisableProgramGroupPage=yes

; Русский язык
[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

; ============================================================
;  Компоненты установки
; ============================================================
[Types]
Name: "compact"; Description: "Vera для текстового чата"
Name: "full"; Description: "Vera с локальным голосом"
Name: "custom"; Description: "Выборочная установка"; Flags: iscustom

[Components]
Name: "main"; Description: "Vera"; Types: full compact custom; Flags: fixed
Name: "stt"; Description: "Sherpa-ONNX — локальное распознавание речи"; Types: full
Name: "tts"; Description: "Supertonic 3 — локальный синтез речи"; Types: full

; ============================================================
;  Файлы приложения
; ============================================================
[Files]
; Основное приложение
Source: "{#StagingDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Components: main

Source: "{#VoiceDir}\stt\*"; DestDir: "{app}\resources\backend"; Flags: ignoreversion recursesubdirs; Components: stt
Source: "{#VoiceDir}\tts\*"; DestDir: "{app}\resources\backend\supertonic3"; Flags: ignoreversion recursesubdirs; Components: tts

; ============================================================
;  Ярлыки
; ============================================================
[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\vera.ico"; AppUserModelID: "ru.agentvera.desktop"
Name: "{group}\Удалить {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\vera.ico"; Tasks: desktopicon
Name: "{userstartup}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--autostart"; IconFilename: "{app}\vera.ico"; Tasks: autostart

[Tasks]
Name: "desktopicon"; Description: "Создать ярлык на рабочем столе"; GroupDescription: "Дополнительно:"
Name: "autostart"; Description: "Запускать Vera при входе в Windows"; GroupDescription: "Дополнительно:"; Flags: checkedonce

; ============================================================
;  Действия после установки
; ============================================================
[Run]
; Запуск приложения после установки
Filename: "{app}\{#MyAppExeName}"; Description: "Запустить {#MyAppName}"; Flags: nowait postinstall skipifsilent

[InstallDelete]
; Remove only obsolete male styles from Vera's private installation.
Type: files; Name: "{app}\resources\backend\supertonic3\voice_styles\M1.json"; Components: tts
Type: files; Name: "{app}\resources\backend\supertonic3\voice_styles\M2.json"; Components: tts
Type: files; Name: "{app}\resources\backend\supertonic3\voice_styles\M3.json"; Components: tts
Type: files; Name: "{app}\resources\backend\supertonic3\voice_styles\M4.json"; Components: tts
Type: files; Name: "{app}\resources\backend\supertonic3\voice_styles\M5.json"; Components: tts
; The frozen backend's private runtime directory. The profile lives separately in Vera\data.
Type: filesandordirs; Name: "{app}\resources\backend\_internal"; Check: HasLegacyBackend
Type: files; Name: "{app}\resources\backend\vera-backend.exe"
; Убираем файлы Chromium и Node-API, принадлежавшие старому дистрибутиву Vera.
Type: files; Name: "{app}\resources\app.asar"
Type: filesandordirs; Name: "{app}\resources\app.asar.unpacked"
Type: files; Name: "{app}\locales\*.pak"
Type: dirifempty; Name: "{app}\locales"
Type: files; Name: "{app}\chrome_100_percent.pak"
Type: files; Name: "{app}\chrome_200_percent.pak"
Type: files; Name: "{app}\resources.pak"
Type: files; Name: "{app}\d3dcompiler_47.dll"
Type: files; Name: "{app}\dxcompiler.dll"
Type: files; Name: "{app}\dxil.dll"
Type: files; Name: "{app}\ffmpeg.dll"
Type: files; Name: "{app}\icudtl.dat"
Type: files; Name: "{app}\libEGL.dll"
Type: files; Name: "{app}\libGLESv2.dll"
Type: files; Name: "{app}\LICENSE.electron.txt"
Type: files; Name: "{app}\LICENSES.chromium.html"
Type: files; Name: "{app}\snapshot_blob.bin"
Type: files; Name: "{app}\v8_context_snapshot.bin"
Type: files; Name: "{app}\vk_swiftshader_icd.json"
Type: files; Name: "{app}\vk_swiftshader.dll"

; ============================================================
;  Удаление

; ============================================================
;  Pascal Script — скачивание llama.cpp и модели
; ============================================================
[Code]

var
  DownloadPage: TDownloadWizardPage;

function HasLegacyBackend(): Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\resources\backend\vera-backend.exe'));
end;

function WebView2Installed(): Boolean;
var
  Version: String;
  Key: String;
begin
  Key := 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  Result := (RegQueryStringValue(HKLM32, Key, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, Key, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ExitCode: Integer;
  Bootstrapper: String;
begin
  Result := '';
  if WebView2Installed() then Exit;
  Bootstrapper := 'MicrosoftEdgeWebview2Setup.exe';
  DownloadPage.Clear;
  DownloadPage.Add('https://go.microsoft.com/fwlink/p/?LinkId=2124703', Bootstrapper, '');
  DownloadPage.Show;
  try
    try
      DownloadPage.Download;
      if not Exec(ExpandConstant('{tmp}\') + Bootstrapper, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) then
        RaiseException('Не удалось запустить установщик Microsoft Edge WebView2.');
      if (ExitCode <> 0) and not WebView2Installed() then
        RaiseException(Format('Установка Microsoft Edge WebView2 завершилась с кодом %d.', [ExitCode]));
      if not WebView2Installed() then
        RaiseException('Microsoft Edge WebView2 Runtime не найден после установки.');
    except
      Result := GetExceptionMessage;
    end;
  finally
    DownloadPage.Hide;
  end;
end;

function OnDownloadProgress(const Url, FileName: String; const Progress, ProgressMax: Int64): Boolean;
begin
  if ProgressMax <> 0 then
    Log(Format('  %s: %d / %d байт', [FileName, Progress, ProgressMax]));
  Result := True;
end;

procedure InitializeWizard;
begin
  DownloadPage := CreateDownloadPage(
    'Загрузка компонентов',
    'Пожалуйста, подождите — идёт скачивание дополнительных компонентов...',
    @OnDownloadProgress
  );
  DownloadPage.ShowBaseNameInsteadOfUrl := True;
end;
