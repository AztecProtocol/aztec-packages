import { BackendType, Barretenberg, BarretenbergSync } from './index.js';

// NIST SP 800-38A, F.2.5/F.2.6 (CBC-AES256), first two blocks.
const key = Buffer.from('603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4', 'hex');
const iv = Buffer.from('000102030405060708090a0b0c0d0e0f', 'hex');
const plaintext = Buffer.from('6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51', 'hex');
const ciphertext = Buffer.from('f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d', 'hex');

describe('aes256 async', () => {
  let api: Barretenberg;

  beforeAll(async () => {
    api = await Barretenberg.new({ threads: 1, backend: BackendType.WasmWorker, skipSrsInit: true });
  });

  afterAll(async () => {
    await api?.destroy();
  });

  it('aes256Encrypt matches the NIST vector', async () => {
    const response = await api.aes256Encrypt({ plaintext, iv, key, length: plaintext.length });
    expect(Buffer.from(response.ciphertext)).toEqual(ciphertext);
  });

  it('aes256Decrypt matches the NIST vector', async () => {
    const response = await api.aes256Decrypt({ ciphertext, iv, key, length: ciphertext.length });
    expect(Buffer.from(response.plaintext)).toEqual(plaintext);
  });
});

describe('aes256 sync', () => {
  let api: BarretenbergSync;

  beforeAll(async () => {
    api = await BarretenbergSync.initSingleton();
  });

  it('aes256Encrypt matches the NIST vector', () => {
    const response = api.aes256Encrypt({ plaintext, iv, key, length: plaintext.length });
    expect(Buffer.from(response.ciphertext)).toEqual(ciphertext);
  });

  it('aes256Decrypt matches the NIST vector', () => {
    const response = api.aes256Decrypt({ ciphertext, iv, key, length: ciphertext.length });
    expect(Buffer.from(response.plaintext)).toEqual(plaintext);
  });

  it('differs from aesEncrypt (AES-128) under the first half of the key', () => {
    const aes128 = api.aesEncrypt({ plaintext, iv, key: key.subarray(0, 16), length: plaintext.length });
    expect(Buffer.from(aes128.ciphertext)).not.toEqual(ciphertext);
  });
});
