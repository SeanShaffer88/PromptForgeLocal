; PromptForge Local — per-user NSIS installer (no admin rights needed).
; Installs to %LOCALAPPDATA%\Programs\PromptForge Local.
; The uninstaller removes the program files but PRESERVES the data\ folder
; (your snippet database) unless it is empty.
Unicode true
Name "PromptForge Local"
OutFile "PromptForgeLocal-v0.1.1-x64-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\PromptForge Local"
RequestExecutionLevel user
SetCompressor /SOLID lzma

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
    SetOutPath "$INSTDIR"
    File "promptforge-local.exe"
    File "config.toml"
    File "README.md"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "$SMPROGRAMS\PromptForge Local.lnk" "$INSTDIR\promptforge-local.exe"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PromptForgeLocal" "DisplayName" "PromptForge Local"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PromptForgeLocal" "UninstallString" "$INSTDIR\Uninstall.exe"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PromptForgeLocal" "DisplayVersion" "0.1.1"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PromptForgeLocal" "Publisher" "Sean Shaffer"
SectionEnd

Section "Uninstall"
    Delete "$INSTDIR\promptforge-local.exe"
    Delete "$INSTDIR\config.toml"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\Uninstall.exe"
    Delete "$SMPROGRAMS\PromptForge Local.lnk"
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PromptForgeLocal"
    ; Remove the install dir only if empty — data\ (snippets.db) is preserved.
    RMDir "$INSTDIR"
SectionEnd
