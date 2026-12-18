# Troubleshooting

| Problem | What to do |
| ------- | ---------- |
| Windows says it protected your PC | The installer is not code-signed. [Check your download](#check-your-download), then **More info** → **Run anyway**. |
| The shortcut does nothing | Another program may use it. Change it in Settings. |
| Nothing is typed into an app run as administrator | Windows blocks this. The text is on the clipboard: press Ctrl+V. |
| "API key was rejected" | Paste the key again and press **Test STT connection**. |
| No microphone | Allow it in Windows Settings → Privacy & security → Microphone, including desktop apps. |
| Anything else | **Privacy & about** → **Open logs folder**, then open an issue. |

## Check your download

Run this next to the downloaded file, and compare the result with the SHA-256
on the release page:

```powershell
certutil -hashfile "Tamtama_0.1.0_x64-setup.exe" SHA256
```

## Updating

Tamtama does not check for updates by itself. **Privacy & about** → **Check for
updates** opens the latest release. Run the new installer over the old one;
your settings and keys are kept. If the installer stops responding, uninstall
first and leave **Delete the application data** unticked.
