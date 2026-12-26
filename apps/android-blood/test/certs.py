"""Certificate authorities and certificates for the tests, in a folder of their own."""
import subprocess, tempfile
d = tempfile.mkdtemp(prefix='opl-tls-')
def run(*a): subprocess.run(a, cwd=d, check=True, capture_output=True)
def ca(n): run('openssl', 'req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes', '-keyout', n + '.key', '-out', n + '.pem', '-days', '30', '-subj', '/CN=' + n, '-addext', 'basicConstraints=critical,CA:TRUE', '-addext', 'keyUsage=critical,keyCertSign')
def leaf(n, by, san, kind='ec', days='20'):
    run('openssl', 'req', '-newkey', *(('ec', '-pkeyopt', 'ec_paramgen_curve:P-256') if kind == 'ec' else ('rsa:2048',)), '-nodes', '-keyout', n + '.key', '-out', n + '.csr', '-subj', '/CN=' + n); open(d + '/x', 'w').write('subjectAltName=%s\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' % san)
    run('openssl', 'x509', '-req', '-in', n + '.csr', '-CA', by + '.pem', '-CAkey', by + '.key', '-CAcreateserial', '-out', n + '.pem', '-extfile', 'x', *(('-not_before', '20200101000000Z', '-not_after', '20210101000000Z') if days == 'old' else ('-days', days)))
