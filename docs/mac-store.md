# IDAR on the Mac App Store

Target the Utilities category, macOS 13 or later for SMAppService, and
the architecture of the build Mac. Only Apple silicon packaging has been
tested. Keep the explicit identifier `dev.facesentinel.desktop`.
The direct DMG, Developer ID and notarization workflow is separate.

## Local preparation

Run from the project root with the locked frontend dependencies installed.
Use `pnpm run store:preview` for an ad hoc sandboxed app and unsigned
installer under `target/mac-store/preview`. This rebuilds the shared
Tauri release bundle. It checks the signed entitlements, manifest, model
and notice bytes and synthetic inference again after expanding the package.
Do not install, distribute or upload this test package.

Run `pnpm run store:check` to list missing local prerequisites. A clean
check confirms input availability only. To prepare a candidate, complete
the following steps.

1. Confirm active Apple Developer Program membership and the correct team
   in [Apple Developer](https://developer.apple.com/account/). Register the
   explicit App ID and create the matching macOS app record in App Store
   Connect. Confirm agreements and access with the account holder.
2. Install [Apple Distribution and Mac Installer Distribution identities](https://developer.apple.com/help/account/certificates/certificates-overview/)
   with their private keys in the build user's Keychain. Create a
   [Mac App Store distribution profile](https://developer.apple.com/help/account/provisioning-profiles/create-an-app-store-provisioning-profile/)
   for that App ID and distribution certificate. Keep it outside Git.
3. Set APPLE_TEAM_ID, FS_STORE_PROFILE (absolute profile path) and
   FS_STORE_BUILD_NUMBER (a fresh positive integer). Supply absolute
   paths for FS_MAC_PROFILE, FS_MAC_EVALUATION and FS_LIVENESS_BANDS
   from the approved calibration. Record checkpoint redistribution
   permission in the model inventory only after evidence review.
4. From a clean reviewed revision run `pnpm run store:package`. The script
   checks profile grants, signs the nested runtime before hashing it,
   embeds the profile and signs the app and installer. The candidate is
   under `target/mac-store/distribution/<number>/IDAR.pkg`.
   Discard output on any failure. No command here uploads anything.
5. Validate with current Apple tooling and follow Apple's
   [upload instructions](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds)
   only after release approval. Use TestFlight before public review.

## Required review before submission

- Verify [sandbox and public API compliance](https://developer.apple.com/app-store/review/guidelines/#software-requirements)
  on a signed installation. Test the Accessibility deep link, permission
  denial, actual lock shortcut, lock confirmation notifications, app hiding
  and restoration. Replace undocumented behavior and remove unsupported
  features and claims before submitting. Never disable the sandbox.
- Test enrollment, cancellation, Keychain isolation, upgrade from prior
  installs, deletion, camera indicators, monitoring after close, recovery,
  login opt-in, sleep and wake. Check for stale legacy login items.
  Complete accuracy, spoof resistance, stability and battery trials.
- Publish only privacy.html, support.html, help.css, help.js and
  facesentinel.svg from frontend/public together over HTTPS. Add real
  publisher contact details and a monitored support channel before hosting.
  Use [Privacy Policy](https://idar.isauthrisk.com/privacy.html) and
  [Support](https://idar.isauthrisk.com/support.html) in App Store Connect once live. Check the links in the
  packaged webview and on a device without the app.
- Review [App Privacy answers](https://developer.apple.com/app-store/app-privacy-details/)
  and PrivacyInfo.xcprivacy against the final binary and every dependency.
  The draft assumes on-device processing, no tracking and no collection.
  Reassess support submissions, website logging and any data leaving the
  Mac. Review biometric disclosures for each territory.
- Provide real screenshots without personal data, age rating, availability,
  pricing, content rights, export compliance answers and reviewer contact.
  Confirm current SDK and upload requirements before each release.

## Listing draft for verified features

**IDAR** · Is Desk Auth Risk

IDAR checks whether you’re at your Mac using its camera. Choose
Strict for continuous checks or Balanced to pause the camera for five
seconds after a successful check. Review recent activity and manage your
enrollment locally. Keep your Mac’s automatic screen lock enabled.

**Keywords** privacy,security,camera,presence,screen,monitoring

**Review notes** Open Setup, grant camera consent and enroll yourself
using macOS verification. No service account is required. Review Diagnostics
before enabling protection. Real lock requests use Accessibility permission
and the system shortcut. Save work before stepping away. Unlock normally
with macOS. Closing the window leaves the menu bar app running. Turn off
protection, delete enrollment in Setup and withdraw consent after testing.
