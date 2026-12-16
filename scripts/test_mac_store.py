import datetime
import hashlib
import unittest

import mac_store as store


class StoreProfile(unittest.TestCase):
    def setUp(self):
        self.team = "ABCDE12345"
        self.now = datetime.datetime(2026, 12, 16)
        self.app = self.team + "." + store.ID
        self.allowed = {store.TEAM: self.team, store.APP_ID: self.app,
                        store.GROUPS: [self.team + ".*"]}
        self.profile = dict(TeamIdentifier=[self.team], ApplicationIdentifierPrefix=[self.team],
                            Entitlements=self.allowed, Platform=["OSX"],
                            DeveloperCertificates=[b"test"],
                            ExpirationDate=self.now + datetime.timedelta(days=1))

    def derive(self):
        return store.profile_entitlements(self.profile, self.team,
                                          hashlib.sha1(b"test").hexdigest().upper(), self.now)

    def test_narrow_grants(self):
        self.allowed["unrelated"] = True
        result = self.derive()
        self.assertEqual(result[store.GROUPS], [self.app])
        self.assertTrue(result["com.apple.security.app-sandbox"])
        self.assertTrue(result["com.apple.security.device.camera"])
        self.assertNotIn("unrelated", result)

    def test_reject_invalid_profiles(self):
        original = self.profile
        for key, value in dict(Platform=["iOS"], ExpirationDate=self.now,
                               DeveloperCertificates=[b"wrong"], TeamIdentifier=["other"],
                               ProvisionedDevices=[], ProvisionsAllDevices=True).items():
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.profile = {**original, key: value}
                self.derive()

    def test_reject_wrong_grants(self):
        for key, value in [(store.APP_ID, self.team + ".*"), (store.GROUPS, []),
                           ("get-task-allow", True), (store.TEAM, "other")]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.profile["Entitlements"] = {**self.allowed, key: value}
                self.derive()
