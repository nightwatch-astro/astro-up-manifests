# Copyright (C) 2024-2026 Sjors Robroek
# SPDX-License-Identifier: AGPL-3.0-only

"""Characterisation tests for convert_manifest: the exact TOML it writes for each input shape.

Run with: python3 -m unittest discover -s scripts
"""

import contextlib
import importlib.util
import io
import os
import tempfile
import unittest

_SPEC = importlib.util.spec_from_file_location(
    "convert_manifests", os.path.join(os.path.dirname(__file__), "convert-manifests.py")
)
assert _SPEC is not None and _SPEC.loader is not None
convert_manifests = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(convert_manifests)

FULL_GITHUB = r"""
id = "nina-app"
name = "N.I.N.A."
description = "Capture"
publisher = 'Nighttime "Imaging"'
homepage = "https://nighttime-imaging.eu"
category = "capture"
type = "application"
slug = "nina"
tags = ["capture", "sequencer"]
aliases = ["nina"]
license = "MPL-2.0"
requires = ["ascom-platform"]
config_paths = ["%LOCALAPPDATA%\\NINA"]

[detection]
method = "file_exists"
file_path = "C:\\Program Files\\NINA\\NINA.exe"
registry_key = "HKLM\\Software\\NINA"
registry_value = "Version"
file_version = true

[detection.fallback]
method = "registry"
file_path = "C:\\fallback.exe"

[install]
method = "innosetup"
scope = "machine"
quiet_args = ["/VERYSILENT", "/NORESTART"]

[remote]
provider = "github"
owner = "isbeorn"
repo = "nina"

[hardware]
device_class = "Camera"
inf_provider = "ZWO"
vid_pid = ["03C3:120A"]
"""

SCRAPE = r"""
id = "phd2"
install = { method = "zip", elevation = false }

[remote]
version_check = "go_scrape"
scrape_url = "https://openphdguiding.org/downloads"
scrape_regex = 'PHD2-(\d+)'
download_url = "https://example.com/phd2.zip"

[backup]
config_paths = ["%APPDATA%\\phd2"]
"""

DIRECT_URL = """
id = "tool"
category = "utility"

[remote]
version_check = "direct_url"
url = "https://example.com/tool.exe"
"""

EXPECTED_FULL_GITHUB = r"""manifest_version = 1
id = "nina-app"
name = "N.I.N.A."
description = "Capture"
publisher = 'Nighttime "Imaging"'
homepage = "https://nighttime-imaging.eu"
category = "capture"
type = "application"
slug = "nina"
tags = ["capture", "sequencer"]
aliases = ["nina"]
license = "MPL-2.0"

[detection]
method = "file"
path = "C:\\Program Files\\NINA\\NINA.exe"
registry_key = "HKLM\\Software\\NINA"
registry_value = "Version"
file_version = true
fallback_method = "registry"
fallback_path = "C:\\fallback.exe"

[install]
method = "inno_setup"
scope = "machine"

[install.switches]
silent = "/VERYSILENT /NORESTART"

[checkver]
provider = "github"
owner = "isbeorn"
repo = "nina"

[dependencies]
requires = ["ascom-platform"]

[hardware]
device_class = "Camera"
inf_provider = "ZWO"
vid_pid = ["03C3:120A"]

[backup]
config_paths = ["%LOCALAPPDATA%\\NINA"]
"""

EXPECTED_SCRAPE = r"""manifest_version = 1
id = "phd2"
name = "phd2"
category = "fallback-dir"
type = "application"
slug = "phd2"

[install]
method = "zip_wrap"

[checkver]
provider = "html_scrape"
url = "https://openphdguiding.org/downloads"
regex = 'PHD2-(\d+)'

[checkver.autoupdate]
url = "https://example.com/phd2.zip"

[backup]
config_paths = ["%APPDATA%\\phd2"]
"""

EXPECTED_DIRECT_URL = r"""manifest_version = 1
id = "tool"
name = "tool"
category = "utility"
type = "application"
slug = "tool"

[install]
method = "exe"
elevation = true

[checkver]
provider = "direct_url"
url = "https://example.com/tool.exe"

[checkver.autoupdate]
url = "https://example.com/tool.exe"
"""


class ConvertManifestTest(unittest.TestCase):
    def convert(self, old_toml, category_from_dir="fallback-dir"):
        with tempfile.TemporaryDirectory() as tmp:
            old_path = os.path.join(tmp, "old.toml")
            new_path = os.path.join(tmp, "new.toml")
            with open(old_path, "w") as f:
                f.write(old_toml)
            with contextlib.redirect_stdout(io.StringIO()):
                converted = convert_manifests.convert_manifest(old_path, new_path, category_from_dir)
            if not os.path.exists(new_path):
                return converted, None
            with open(new_path) as f:
                return converted, f.read()

    def test_full_github_manifest(self):
        self.assertEqual(self.convert(FULL_GITHUB), (True, EXPECTED_FULL_GITHUB))

    def test_scrape_manifest_with_default_category_and_old_config_paths(self):
        self.assertEqual(self.convert(SCRAPE), (True, EXPECTED_SCRAPE))

    def test_direct_url_manifest_without_install_section(self):
        self.assertEqual(self.convert(DIRECT_URL), (True, EXPECTED_DIRECT_URL))

    def test_manifest_without_id_is_skipped_and_writes_nothing(self):
        self.assertEqual(self.convert('name = "x"\n'), (False, None))


if __name__ == "__main__":
    unittest.main()
