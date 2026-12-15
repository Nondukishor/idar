; FaceSentinel installer hooks. The Tauri template already removes the HKCU Run
; startup value and, when "Delete the application data" is ticked, the
; %APPDATA% and %LOCALAPPDATA% folders for the bundle identifier. These folders
; hold settings, the activity log and DPAPI-protected templates.

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $DeleteAppDataCheckboxState <> 1
    IfSilent +2
      MessageBox MB_OK|MB_ICONINFORMATION "FaceSentinel settings, enrolled templates and the activity log were kept in $LOCALAPPDATA\${BUNDLEID}. Run the uninstaller again with $\"Delete the application data$\" selected, or delete that folder, to remove them."
  ${EndIf}
!macroend
