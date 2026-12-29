; The setup for Windows. scripts/desktopBundle.ts builds it and passes
;   NAME      what people know the app by
;   ID        what Windows knows it by
;   PROGRAM   the name of its file, without .exe
;   SCHEME    what its links begin with
;   FOLDER    its folder among those of all apps
;   PLACE     where it goes the first time
;   VERSION   its version, and NUMBERS the same as four numbers
;   FILES     the folder with all that is installed, and LISTS a file that names every one of them
;   ICON      its icon
;   OUT       where the setup goes
;
; It takes the place of the setup the app had before, which Tauri made: the same folder, the same entry among the
; programs of Windows, the same shortcuts and the same words on its command line. The app runs it to update itself:
;   /S        shows nothing
;   /UPDATE   the app is there already and is about to close
;   /R        opens the app again
Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
RequestExecutionLevel user
; Each file by itself, so that one that isn't needed costs no time.
SetCompressor lzma
SetCompressorDictSize 64
; A file that can't be written ends the setup. Nothing is left out.
AllowSkipFiles off
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include x64.nsh
!include Win\COM.nsh
!include Win\Propkey.nsh
!include Win\RestartManager.nsh
!include "${LISTS}"

; Tests have places of their own.
!define /ifndef MAKER "getpolar"
!define /ifndef MENU "$SMPROGRAMS"
!define /ifndef DESK "$DESKTOP"
!define /ifndef PINS "$APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
!define MEMORY "Software\${MAKER}\${NAME}"
!define PACKAGES "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define UNINSTALL "${PACKAGES}\${NAME}"
!define OPENS "Software\Classes\Applications\${PROGRAM}.exe"
!define LINKS "Software\Classes\${SCHEME}"
!define APP "$INSTDIR\${PROGRAM}.exe"
; What comes and what goes, while one takes the place of the other.
!define NEW "$INSTDIR\.new"
!define OLD "$INSTDIR\.old"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "${PLACE}"
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${NUMBERS}"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

Var IsUpdate  ; 1 if the app itself started this
Var Opens     ; 1 if the app opens once this is done
Var IsThere   ; 1 if some version was installed here
Var Package   ; the key of a version that was installed for everybody, as a package of Windows

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfThere
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "${APP}"
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Create a shortcut on the desktop"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION PutOnDesktop
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowFinish
!insertmacro MUI_PAGE_FINISH
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; ------------------------------------------------------------------------------------------------ Shortcuts

; Calls WHAT for the shortcut at PATH, with what it opens in $2, IShellLink in $0 and IPersistFile in $1. Changes $0 to
; $5.
!macro WithShortcut PATH WHAT
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${PATH}",${STGM_READWRITE}).r2'
      ${If} $2 = 0
        ; As it is written there, also if that is gone.
        ${IShellLink::GetPath} $0 '(.r2,260,0,4)'
        !insertmacro ${WHAT} "${PATH}"
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

; Points a shortcut at this app and gives it the name the windows of the app have. The taskbar knows by that name that
; they belong together.
!macro Claim PATH
  ${IShellLink::SetPath} $0 '("${APP}")'
  ${IShellLink::SetIconLocation} $0 '("${APP}",0)'
  ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r3)'
  ${If} $3 P<> 0
    System::Call 'oleaut32::SysAllocString(w "${ID}")p.r2'
    System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
    System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i4 $2)p.r5'
    ${IPropertyStore::SetValue} $3 '($4,$5)'
    ${IPropertyStore::Commit} $3 ""
    System::Call 'oleaut32::SysFreeString(p r2)'
    System::Free $4
    System::Free $5
    ${IUnknown::Release} $3 ""
  ${EndIf}
  ${IPersistFile::Save} $1 '("${PATH}",1)'
  ; The taskbar draws it anew.
  System::Call 'shell32::SHChangeNotify(i 0x2000, i 0x1005, w "${PATH}", p 0)'
!macroend

; The same, for one that opens this app or the one that was installed for everybody.
!macro ClaimIfOurs PATH
  ${If} $2 == "${APP}"
  ${OrIf} $2 == "$PROGRAMFILES64\${NAME}\${PROGRAM}.exe"
    !insertmacro Claim "${PATH}"
  ${EndIf}
!macroend

!macro PutShortcut PATH
  SetOutPath "$INSTDIR"
  CreateShortcut "${PATH}" "${APP}"
  !insertmacro WithShortcut "${PATH}" Claim
!macroend

!macro Unpin PATH
  ${If} $2 == "${APP}"
    StrCpy $R9 1
    !insertmacro ComHlpr_CreateInProcInstance ${CLSID_StartMenuPin} ${IID_IStartMenuPinnedList} r3 ""
    ${If} $3 P<> 0
      System::Call 'shell32::SHCreateItemFromParsingName(w "${PATH}", p 0, g "${IID_IShellItem}", *p .r4)'
      ${If} $4 P<> 0
        ${IStartMenuPinnedList::RemoveFromList} $3 '(r4)'
        ${IUnknown::Release} $4 ""
      ${EndIf}
      ${IUnknown::Release} $3 ""
    ${EndIf}
  ${EndIf}
!macroend

!macro DropShortcut PATH
  StrCpy $R9 0
  !insertmacro WithShortcut "${PATH}" Unpin
  ${If} $R9 = 1
    Delete "${PATH}"
  ${EndIf}
!macroend

Function PutOnDesktop
  !insertmacro PutShortcut "${DESK}\${NAME}.lnk"
FunctionEnd

; Those somebody pinned to the taskbar.
Function ClaimPins
  FindFirst $R1 $R2 "${PINS}\*.lnk"
  ${DoWhile} $R2 != ""
    !insertmacro WithShortcut "${PINS}\$R2" ClaimIfOurs
    FindNext $R1 $R2
  ${Loop}
  FindClose $R1
FunctionEnd

; ------------------------------------------------------------------------------------------------ Closing the app

!macro Closing UN
; How many programs run out of this folder goes to $R0. If $R3 is 1, they are closed.
Function ${UN}Running
  StrCpy $R0 0
  !insertmacro RestartManager_StartSession $R1
  ${If} $R1 != ""
    !insertmacro RestartManager_RegisterFile $R1 "${APP}"
    !insertmacro RestartManager_RegisterFile $R1 "$INSTDIR\mpv.exe"
    ${If} $R3 = 1
      !insertmacro RestartManager_Shutdown $R1
    ${EndIf}
    System::Call 'rstrtmgr::RmGetList(i $R1, *i .R0, *i 0, p 0, *i 0)'
    !insertmacro RestartManager_EndSession $R1
  ${EndIf}
FunctionEnd

; A program that runs can't be replaced.
Function ${UN}Close
  StrCpy $R3 0
  StrCpy $R2 0
  ${Do}
    Call ${UN}Running
    ${If} $R0 = 0
      Return
    ${EndIf}
    ; It closes by itself right after it began an update.
    ${If} $IsUpdate = 0
    ${OrIf} $R2 >= 80
      ${ExitDo}
    ${EndIf}
    Sleep 100
    IntOp $R2 $R2 + 1
  ${Loop}
  ${If} $IsUpdate = 0
  ${AndIf} ${Cmd} `MessageBox MB_OKCANCEL|MB_ICONINFORMATION "${NAME} is open. Press OK to close it and go on." /SD IDOK IDCANCEL`
    SetErrorLevel 1
    Abort
  ${EndIf}
  StrCpy $R3 1
  Call ${UN}Running
FunctionEnd
!macroend
!insertmacro Closing ""
!insertmacro Closing "un."

; ------------------------------------------------------------------------------------------------ The version before

; The key of a version that was installed for everybody goes to $Package. There was such a package until 0.25.0.
Function FindPackage
  StrCpy $Package ""
  StrCpy $R1 0
  ${Do}
    EnumRegKey $R2 HKLM "${PACKAGES}" $R1
    ${If} $R2 == ""
      ${ExitDo}
    ${EndIf}
    IntOp $R1 $R1 + 1
    ReadRegStr $R3 HKLM "${PACKAGES}\$R2" "DisplayName"
    ReadRegStr $R4 HKLM "${PACKAGES}\$R2" "Publisher"
    ReadRegDWORD $R5 HKLM "${PACKAGES}\$R2" "WindowsInstaller"
    ${If} $R3 == "${NAME}"
    ${AndIf} $R4 == "${MAKER}"
    ${AndIf} $R5 = 1
      StrCpy $Package $R2
      ${ExitDo}
    ${EndIf}
  ${Loop}
FunctionEnd

; This version is for whoever is signed in, so the other one would only stay behind. Windows asks before it goes. If
; the answer is no, both are there, and the next update asks again.
Function DropPackage
  SetShellVarContext all
  StrCpy $R1 "$DESKTOP\${NAME}.lnk"
  SetShellVarContext current
  ${If} ${FileExists} $R1
    Call PutOnDesktop
  ${EndIf}
  ExecShellWait "runas" "$SYSDIR\msiexec.exe" "/x $Package /qn /norestart" SW_HIDE
FunctionEnd

Function .onInit
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  ${GetParameters} $R0
  StrCpy $IsUpdate 0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $IsUpdate 1
  ${EndIf}
  StrCpy $Opens 0
  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
    StrCpy $Opens 1
    ; The app that opens at the end may come to the front, as the one that closes was there.
    System::Call 'user32::AllowSetForegroundWindow(i -1)'
  ${EndIf}

  ; /D= on the command line goes before where it was.
  ReadRegStr $R1 HKCU "${MEMORY}" ""
  ${If} $R1 != ""
  ${AndIf} $INSTDIR == "${PLACE}"
    StrCpy $INSTDIR $R1
  ${EndIf}
  StrCpy $IsThere 0
  ${If} ${FileExists} "${APP}"
    StrCpy $IsThere 1
  ${EndIf}
  Call FindPackage
FunctionEnd

Function SkipIfThere
  ${If} $IsThere = 1
    Abort
  ${EndIf}
FunctionEnd

Function ShowFinish
  ; Whoever took it off the desktop does not want it back with each version.
  ${If} $IsThere = 1
    SendMessage $mui.FinishPage.ShowReadme ${BM_SETCHECK} ${BST_UNCHECKED} 0
  ${EndIf}
FunctionEnd

; ------------------------------------------------------------------------------------------------ Installing

; The SHA-256 of the file at $R1 goes to $R0.
Function Hash
  StrCpy $R0 ""
  System::Call 'kernel32::CreateFile(w R1, i 0x80000000, i 1, p 0, i 3, i 0x08000000, p 0)p.r0'
  ${If} $0 P<> -1
    System::Call 'kernel32::GetFileSize(p r0, p 0)i.r1'
    System::Call 'kernel32::CreateFileMapping(p r0, p 0, i 2, i 0, i 0, p 0)p.r2'
    ${If} $2 P<> 0
      System::Call 'kernel32::MapViewOfFile(p r2, i 4, i 0, i 0, p 0)p.r3'
      ${If} $3 P<> 0
        System::Alloc 32
        Pop $4
        ; 0x41 stands for SHA-256.
        System::Call 'bcrypt::BCryptHash(p 0x41, p 0, i 0, p r3, i r1, p r4, i 32)i.r5'
        ${If} $5 = 0
          System::Call 'crypt32::CryptBinaryToString(p r4, i 32, i 0x4000000C, w .R0, *i 65)'
        ${EndIf}
        System::Free $4
        System::Call 'kernel32::UnmapViewOfFile(p r3)'
      ${EndIf}
      System::Call 'kernel32::CloseHandle(p r2)'
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
FunctionEnd

!macro MakeFolder FOLDER
  CreateDirectory "$INSTDIR\${FOLDER}"
!macroend
!macro MakeNewFolder FOLDER
  CreateDirectory "${NEW}\${FOLDER}"
!macroend
!macro MakeOldFolder FOLDER
  CreateDirectory "${OLD}\${FOLDER}"
!macroend
!macro Unpack FILE
  !if "${FILE}" == "mpv.exe"
    ; Most versions have the same one, and it is most of what there is to unpack.
    StrCpy $R1 "$INSTDIR\${FILE}"
    Call Hash
    ${If} $R0 != "${MPV}"
  !endif
  File "/oname=${NEW}\${FILE}" "${FILES}\${FILE}"
  !if "${FILE}" == "mpv.exe"
    ${EndIf}
  !endif
!macroend
; Somebody who looks for viruses may hold a file for a moment.
!macro Move FROM TO
  StrCpy $R1 0
  ${Do}
    ClearErrors
    Rename "${FROM}" "${TO}"
    ${IfNot} ${Errors}
      ${ExitDo}
    ${EndIf}
    Sleep 100
    IntOp $R1 $R1 + 1
  ${LoopUntil} $R1 >= 50
  ${If} $R1 >= 50
    StrCpy $R8 1
  ${EndIf}
!macroend
!macro MoveIn FILE
  ${If} $R8 = 0
  ${AndIf} ${FileExists} "${NEW}\${FILE}"
    ${If} ${FileExists} "$INSTDIR\${FILE}"
      !insertmacro Move "$INSTDIR\${FILE}" "${OLD}\${FILE}"
    ${EndIf}
    ${If} $R8 = 0
      !insertmacro Move "${NEW}\${FILE}" "$INSTDIR\${FILE}"
    ${EndIf}
  ${EndIf}
!macroend
!macro PutBack FILE
  ${If} ${FileExists} "${OLD}\${FILE}"
    Delete "$INSTDIR\${FILE}"
    Rename "${OLD}\${FILE}" "$INSTDIR\${FILE}"
  ${EndIf}
!macroend
!macro DropFile FILE
  Delete "$INSTDIR\${FILE}"
!macroend
!macro DropFolder FOLDER
  RMDir "$INSTDIR\${FOLDER}"
!macroend

; What versions before this one had. The folder can hold more than that, which is somebody else's.
!macro EachFormer WHAT
  !insertmacro ${WHAT} "fonts\OpenDyslexic-Regular.otf"
  !insertmacro ${WHAT} "fonts\OpenDyslexic-Bold.otf"
  !insertmacro ${WHAT} "licenses\Hanken Grotesk\OFL.txt"
  !insertmacro ${WHAT} "licenses\Instrument Sans\OFL.txt"
  !insertmacro ${WHAT} "licenses\Mona Sans\OFL.txt"
  !insertmacro ${WHAT} "licenses\Onest\OFL.txt"
  !insertmacro ${WHAT} "licenses\OpenDyslexic\OFL.txt"
  !insertmacro ${WHAT} "licenses\Polarity Sans\FONTLOG.txt"
  !insertmacro ${WHAT} "licenses\Polarity Sans\OFL.txt"
!macroend
!macro EachFormerFolder WHAT
  !insertmacro ${WHAT} "fonts"
  !insertmacro ${WHAT} "licenses\Hanken Grotesk"
  !insertmacro ${WHAT} "licenses\Instrument Sans"
  !insertmacro ${WHAT} "licenses\Mona Sans"
  !insertmacro ${WHAT} "licenses\Onest"
  !insertmacro ${WHAT} "licenses\OpenDyslexic"
  !insertmacro ${WHAT} "licenses\Polarity Sans"
!macroend

!macro Opens KIND
  WriteRegStr HKCU "${OPENS}\SupportedTypes" ".${KIND}" ""
!macroend

Section
  ; All of it is unpacked before anything changes. A full disk or a power cut leaves the app as it was.
  SetOutPath "$INSTDIR"
  RMDir /r "${NEW}"
  RMDir /r "${OLD}"
  CreateDirectory "${NEW}"
  !insertmacro EachFolder MakeNewFolder
  !insertmacro EachFile Unpack
  ; The last one. The app waits for it before it closes.
  WriteUninstaller "${NEW}\uninstall.exe"

  Call Close
  CreateDirectory "${OLD}"
  !insertmacro EachFolder MakeOldFolder
  !insertmacro EachFolder MakeFolder
  StrCpy $R8 0
  !insertmacro EachFile MoveIn
  !insertmacro MoveIn uninstall.exe
  ${If} $R8 = 1
    !insertmacro EachFile PutBack
    !insertmacro PutBack uninstall.exe
    RMDir /r "${OLD}"
    SetErrorLevel 2
    Abort "Some files of ${NAME} can't be replaced."
  ${EndIf}
  RMDir /r "${NEW}"
  RMDir /r "${OLD}"
  !insertmacro EachFormer DropFile
  !insertmacro EachFormerFolder DropFolder

  WriteRegStr HKCU "${MEMORY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "${APP}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "${MAKER}"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "MainBinaryName" "${PROGRAM}.exe"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" ${KILOBYTES}

  WriteRegStr HKCU "${LINKS}" "" "URL:${NAME}"
  WriteRegStr HKCU "${LINKS}" "URL Protocol" ""
  WriteRegStr HKCU "${LINKS}\DefaultIcon" "" "${APP},0"
  WriteRegStr HKCU "${LINKS}\shell\open\command" "" '"${APP}" "%1"'

  ; Puts it among the programs of "Open with", and changes nothing about which one opens films.
  WriteRegStr HKCU "${OPENS}" "FriendlyAppName" "${NAME}"
  WriteRegStr HKCU "${OPENS}\shell\open\command" "" '"${APP}" "%1"'
  !insertmacro EachKind Opens

  ; Whoever moved or removed a shortcut keeps it that way.
  ${If} $IsUpdate = 0
  ${OrIf} $Package != ""
    !insertmacro PutShortcut "${MENU}\${NAME}.lnk"
  ${Else}
    !insertmacro WithShortcut "${MENU}\${NAME}.lnk" ClaimIfOurs
  ${EndIf}
  !insertmacro WithShortcut "${DESK}\${NAME}.lnk" ClaimIfOurs
  Call ClaimPins
  ; Windows reads icons and what opens what anew.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
SectionEnd

Function .onInstSuccess
  ${If} ${Silent}
  ${AndIf} $Opens = 1
    Exec '"${APP}"'
  ${EndIf}
  ${If} $Package != ""
    Call DropPackage
  ${EndIf}
FunctionEnd

; Nothing changed, so the app that is there opens again.
Function .onInstFailed
  RMDir /r "${NEW}"
  ${If} ${Silent}
  ${AndIf} $Opens = 1
  ${AndIf} ${FileExists} "${APP}"
    Exec '"${APP}"'
  ${EndIf}
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
FunctionEnd

; ------------------------------------------------------------------------------------------------ Uninstalling

Function un.onInit
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  StrCpy $IsUpdate 0
FunctionEnd

Section "un.${NAME}"
  SectionIn RO
  Call un.Close
  ; Windows announces nothing any more, and links go back to whoever had them.
  ExecWait '"${APP}" --forget'
  !insertmacro DropShortcut "${MENU}\${NAME}.lnk"
  !insertmacro DropShortcut "${DESK}\${NAME}.lnk"
  SetOutPath "$TEMP"
  !insertmacro EachFile DropFile
  !insertmacro EachFolderBack DropFolder
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  ReadRegStr $R1 HKCU "${LINKS}\shell\open\command" ""
  ${If} $R1 == '"${APP}" "%1"'
    DeleteRegKey HKCU "${LINKS}"
  ${EndIf}
  DeleteRegKey HKCU "${OPENS}"
  DeleteRegKey HKCU "${UNINSTALL}"
  DeleteRegKey HKCU "${MEMORY}"
  DeleteRegKey /ifempty HKCU "Software\${MAKER}"
  ; What can be fetched again.
  RMDir /r "$LOCALAPPDATA\${FOLDER}\cache"
  RMDir /r "$LOCALAPPDATA\${FOLDER}\tools"
  RMDir /r "$LOCALAPPDATA\${FOLDER}\logs"
  RMDir "$LOCALAPPDATA\${FOLDER}"
SectionEnd

; Downloaded films lie elsewhere and stay in any case.
Section /o "un.My List, progress and settings"
  RMDir /r "$APPDATA\${FOLDER}"
  RMDir /r "$LOCALAPPDATA\${FOLDER}"
SectionEnd
