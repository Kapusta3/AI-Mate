' Запуск нативного оверлея AI Mate.
Set fso = CreateObject("Scripting.FileSystemObject")
Set sh  = CreateObject("WScript.Shell")
dir = fso.GetParentFolderName(WScript.ScriptFullName)
sh.CurrentDirectory = dir
app = dir & "\target\release\ai-mate.exe"
If Not fso.FileExists(app) Then
  MsgBox "Build AI Mate with cargo build --release first.", 48, "AI Mate"
  WScript.Quit 1
End If
sh.Run """" & app & """ --project """ & dir & """", 0, False
