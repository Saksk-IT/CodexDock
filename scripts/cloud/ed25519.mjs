// A one-use test key stays in this process. No private key is required for verification.
import { createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';

const message = readFileSync(0);
if (process.argv[2] === 'simulate') {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  process.stdout.write(JSON.stringify({
    key: publicKey.export({ format: 'jwk' }).x,
    signature: sign(null, message, privateKey).toString('base64'),
  }));
} else {
  const [, , publicKey, signature] = process.argv;
  const key = createPublicKey({
    key: { kty: 'OKP', crv: 'Ed25519', x: Buffer.from(publicKey, 'base64').toString('base64url') },
    format: 'jwk',
  });
  if (!verify(null, message, key, Buffer.from(signature, 'base64'))) process.exitCode = 1;
}
