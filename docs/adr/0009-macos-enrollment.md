# 0009 — macOS verification and keychain enrollment

The user asked to verify and enroll on a Mac before Windows hardware gates
close. This brings part of Phase 8 forward. Only enrollment is
enabled. Monitoring, locking and arming stay off.

LocalAuthentication's `DeviceOwnerAuthentication` is the supported macOS
equivalent of Windows Hello verification. It offers biometrics and the
account password. A new `LAContext` per operation, with the default zero
reuse duration, keeps each authorization scoped to a single change, as the
plan requires.

Templates are stored in the login keychain rather than an encrypted file.
This avoids managing a separate key. The legacy keychain is used because
the data-protection keychain requires a signed app with a keychain access
group. When releases are signed, move the item there with
`kSecAttrAccessibleWhenUnlockedThisDeviceOnly` and keep the same encoding.
The storage protocol is shared with Windows. Start and save each
authenticate, and dropping a candidate writes nothing.

Enrollment runs without liveness, because the MiniFASNet bands have no
calibrated values and inventing them would be a security policy choice.
The UI labels this, matching the plan's development-mode rule. The Windows
dashboard keeps enrollment disabled until its own gates pass.
