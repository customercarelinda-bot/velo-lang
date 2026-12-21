!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
Var AssocCheck
Var AssocChoice
Page custom StudioOptions StudioOptionsLeave

Function StudioOptions
  IfSilent done
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0 2u 100% 26u "Velo Studio   /   文件关联"
  Pop $0
  ${NSD_CreateCheckbox} 0 32u 100% 18u "用 Velo Studio 打开 .vl 脚本和 .vlh 头文件"
  Pop $AssocCheck
  ${NSD_CreateLabel} 10u 60u 95% 48u "仅修改当前用户的文件关联。若 Windows 已锁定其他默认应用，请在系统的「默认应用」设置中手动选择 Velo Studio。"
  Pop $0
  ${If} $AssocChoice == 1
    ${NSD_Check} $AssocCheck
  ${EndIf}
  nsDialogs::Show
  done:
FunctionEnd
Function StudioOptionsLeave
  ${NSD_GetState} $AssocCheck $AssocChoice
FunctionEnd

!macro VeloAssociate Ext Prog Label
  ReadRegStr $1 HKCU "Software\Classes\.${Ext}" ""
  ${If} $1 != "${Prog}"
    WriteRegStr HKCU "Software\Classes\${Prog}" "Previous" "$1"
  ${EndIf}
  WriteRegStr HKCU "Software\Classes\${Prog}" "" "${Label}"
  WriteRegStr HKCU "Software\Classes\${Prog}\DefaultIcon" "" '"$INSTDIR\VeloStudio.exe",0'
  WriteRegStr HKCU "Software\Classes\${Prog}\shell\open\command" "" '"$INSTDIR\VeloStudio.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.${Ext}" "" "${Prog}"
  WriteRegStr HKCU "Software\Classes\.${Ext}\OpenWithProgids" "${Prog}" ""
!macroend

!macro VeloRestore Ext Prog
  ReadRegStr $2 HKCU "Software\Classes\${Prog}\shell\open\command" ""
  ${If} $2 == '"$INSTDIR\VeloStudio.exe" "%1"'
    ReadRegStr $1 HKCU "Software\Classes\.${Ext}" ""
    ${If} $1 == "${Prog}"
      ReadRegStr $1 HKCU "Software\Classes\${Prog}" "Previous"
      ${If} $1 == ""
        DeleteRegValue HKCU "Software\Classes\.${Ext}" ""
      ${Else}
        WriteRegStr HKCU "Software\Classes\.${Ext}" "" "$1"
      ${EndIf}
    ${EndIf}
    DeleteRegValue HKCU "Software\Classes\.${Ext}\OpenWithProgids" "${Prog}"
    DeleteRegKey /ifempty HKCU "Software\Classes\.${Ext}\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.${Ext}"
    DeleteRegKey HKCU "Software\Classes\${Prog}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Silent installs leave preferences alone unless the caller opts in.
  ${If} ${Silent}
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/Associate" $1
    ${IfNot} ${Errors}
      StrCpy $AssocChoice 1
    ${EndIf}
    ClearErrors
  ${EndIf}
  ${If} $AssocChoice == 1
    !insertmacro VeloAssociate "vl" "VeloStudio5.Source" "Velo Script"
    !insertmacro VeloAssociate "vlh" "VeloStudio5.Header" "Velo Header"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro VeloRestore "vl" "VeloStudio5.Source"
  !insertmacro VeloRestore "vlh" "VeloStudio5.Header"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
