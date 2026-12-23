# Steps that need a human

Every point where the work stopped and waited for someone's hands, and how a tool notices it is done. Never wait on a state that can be checked: ask the device, say which button to press, and stop when the state shows up.

The first rows exist on most tablets. Fill in what this one does, and add a row for each new stop.

| # | Situation | What the person does | How a tool detects it is done | What went wrong here |
|---|---|---|---|---|
| 1 | The PC has no driver for the bootloader (Windows) | | `fastboot devices` lists the device | |
| 2 | USB debugging is off after a flash | Developer options, USB debugging on, accept the PC key | `adb devices` shows `device` | |
| 3 | Fastboot is needed and `adb` is not available | | the `fastboot` USB id and `fastboot getvar product` | |
| 4 | The bootloader hangs | | the fastboot USB device disappears | |
| 5 | Boot loop after a flash | | the early-boot USB id keeps coming and going | |
| 6 | Low battery | Plug it in until 50% or more | `dumpsys battery` | |
| 7 | Passwords and logins | The user types them | the app shows its page | |
| 8 | Flash approval | The user says yes to each flash | an explicit yes in chat | |
