import random
import unittest
from select_checks import VERSION_FILES, only_package_version

# A fixed seed keeps a failure repeatable; each case names its inputs.
SEED = 20261130
CASES = 400


def number(rng):
    return str(rng.choice([0, rng.randint(1, 9), rng.randint(10, 400)]))


def stable(rng):
    return '.'.join(number(rng) for _ in range(3))


def unstable(rng):
    """A version Cargo would refuse or that is not a plain release."""
    parts = [number(rng) for _ in range(3)]
    fault = rng.choice(['leading zero', 'prerelease', 'build', 'short', 'long', 'blank'])
    if fault == 'leading zero':
        parts[rng.randrange(3)] = '0' + str(rng.randint(0, 99))
    version = '.'.join(parts)
    return {'prerelease': f'{version}-nightly.20261130.1', 'build': f'{version}+7',
            'short': '.'.join(parts[:2]), 'long': f'{version}.1', 'blank': ''}.get(fault, version)


def manifest(path, version, dependency='1.0.200', edition='2024'):
    name = VERSION_FILES[path]
    if path.endswith('.toml'):
        return (f'[package]\nname = "{name}"\nversion = "{version}"\nedition = "{edition}"\n'
                f'[dependencies]\nserde = "{dependency}"\n')
    return (f'version = 4\n[[package]]\nname = "{name}"\nversion = "{version}"\n'
            f'[[package]]\nname = "serde"\nversion = "{dependency}"\nchecksum = "{edition}"\n')


class OnlyPackageVersionProperties(unittest.TestCase):
    # 1af62fca: a version bump is skipped only when both sides carry a plain
    # release version of our own package and nothing else differs.
    def test_only_a_change_between_release_versions_is_metadata(self):
        rng = random.Random(SEED)
        for _ in range(CASES):
            path = rng.choice(sorted(VERSION_FILES))
            before, after = stable(rng), stable(rng)
            with self.subTest(path=path, before=before, after=after):
                self.assertTrue(only_package_version(path, manifest(path, before), manifest(path, after)))
            broken = unstable(rng)
            sides = rng.choice([(broken, after), (before, broken), (broken, broken)])
            with self.subTest(path=path, sides=sides):
                self.assertFalse(only_package_version(path, manifest(path, sides[0]), manifest(path, sides[1])))

    # The other half of the same rule: a dependency or setting that changes
    # beside the version always keeps the full checks.
    def test_any_other_difference_keeps_the_checks(self):
        rng = random.Random(SEED + 1)
        for _ in range(CASES):
            path = rng.choice(sorted(VERSION_FILES))
            before, after = stable(rng), stable(rng)
            change = rng.choice([{'dependency': stable(rng) + '-x'}, {'edition': stable(rng)}])
            with self.subTest(path=path, before=before, after=after, change=change):
                self.assertFalse(only_package_version(path, manifest(path, before), manifest(path, after, **change)))


if __name__ == '__main__':
    unittest.main()
