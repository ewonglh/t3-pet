# t3-pet's NSIS customisation (#193). electron-builder includes this file into both the
# installer and the uninstaller build, and at the very top of the generated script, before
# `installer.nsi` pulls in MUI2. So MUI macros are only used inside macros that the
# templates insert later (`customPageAfterChangeDir`, `customInstall`, `customUnInstall`),
# never at this file's top level.
#
# The desktop shortcut is optional: the installer shows a "Create a desktop shortcut"
# checkbox, ticked by default, instead of always making one. electron-builder's own
# shortcut handling is switched off (build.nsis.createDesktopShortcut: false), so these
# macros are the only place that writes or removes the desktop link. A silent update
# (`--updated`) skips both, so it neither adds a shortcut the user declined nor removes
# one they kept; the update's silent uninstall also passes --keep-shortcuts.

!include nsDialogs.nsh

# Only the installer has the page and the install step; the uninstaller compile of this file
# must not declare variables nothing uses (electron-builder builds with warnings as errors).
!ifndef BUILD_UNINSTALLER
  Var createDesktopShortcut
  Var desktopShortcutCheck
!endif

# Default before any page runs, so a silent fresh install (/S) still creates the shortcut,
# as it did before this option existed.
!macro customInit
  StrCpy $createDesktopShortcut "1"
!macroend

# A page after the folder choice, before the files are copied.
!macro customPageAfterChangeDir
  Page custom DesktopShortcutPageCreate DesktopShortcutPageLeave

  Function DesktopShortcutPageCreate
    # On an update the installer must not touch the shortcut either way, so skip the page.
    ${if} ${isUpdated}
      Abort
    ${endif}

    !insertmacro MUI_HEADER_TEXT "Choose installation options" "Select whether t3-pet is also added to your desktop."

    nsDialogs::Create 1018
    Pop $0
    ${if} $0 == error
      Abort
    ${endif}

    ${NSD_CreateCheckbox} 0 0 100% 12u "Create a desktop shortcut"
    Pop $desktopShortcutCheck
    ${if} $createDesktopShortcut == "1"
      ${NSD_Check} $desktopShortcutCheck
    ${endif}

    nsDialogs::Show
  FunctionEnd

  Function DesktopShortcutPageLeave
    ${NSD_GetState} $desktopShortcutCheck $0
    ${if} $0 == ${BST_CHECKED}
      StrCpy $createDesktopShortcut "1"
    ${else}
      StrCpy $createDesktopShortcut "0"
    ${endif}
  FunctionEnd
!macroend

# The same name, target and icon as the Start menu entry electron-builder creates.
# $newDesktopLink and $appExe are set by setLinkVars and installSection before this runs.
!macro customInstall
  ${ifNot} ${isUpdated}
    ${if} $createDesktopShortcut == "1"
      CreateShortCut "$newDesktopLink" "$appExe" "" "$appExe" 0 "" "" "${APP_DESCRIPTION}"
      ClearErrors
      WinShell::SetLnkAUMI "$newDesktopLink" "${APP_ID}"
    ${elseif} ${FileExists} "$newDesktopLink"
      # A reinstall with the box unticked: the user does not want one, so take it away.
      WinShell::UninstShortcut "$newDesktopLink"
      Delete "$newDesktopLink"
    ${endif}
    System::Call 'Shell32::SHChangeNotify(i 0x8000000, i 0, i 0, i 0)'
  ${endif}
!macroend

# Uninstall removes the shortcut if it exists. --keep-shortcuts is passed by the uninstaller
# that an update runs, and must not take a shortcut away.
!macro customUnInstall
  ${ifNot} ${isKeepShortcuts}
    ${if} ${FileExists} "$oldDesktopLink"
      WinShell::UninstShortcut "$oldDesktopLink"
      Delete "$oldDesktopLink"
    ${endif}
  ${endif}
!macroend
