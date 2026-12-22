# @aztec-labs/foundation

Version: v6.2.0

## Quick Import Reference

```typescript
import {
  AbortError,
  BadRequestError,
  BaseBuffer32,
  Buffer16,
  Buffer32,
  // ... and more
} from '@aztec-labs/foundation';
```

## Classes

### AbortError

Represents an error thrown when an operation is aborted.

Extends: `Error`

**Constructor**
```typescript
new AbortError(message?: string)
```

**Properties**
- `readonly name: "AbortError"`

### BadRequestError

Extends: `Error`

**Constructor**
```typescript
new BadRequestError(message: string)
```

### BaseBuffer32

Abstract unbranded base class for 32-byte buffers. Extend this instead of Buffer32 when defining a branded subtype to avoid inheriting Buffer32's `_branding`.

**Constructor**
```typescript
new BaseBuffer32(buffer: Buffer)
```

**Properties**
- `buffer: Buffer` - The buffer containing the data.
- `static SIZE: number` - The size of the buffer in bytes.

**Methods**
- `[custom]() => string`
- `equals(hash: BaseBuffer32) => boolean` - Checks if this and another buffer are equal.
- `isZero() => boolean` - Returns true if all bytes are zero.
- `toBigInt() => bigint` - Convert to a big int.
- `toBuffer() => Buffer<ArrayBufferLike>` - Returns the raw buffer.
- `toJSON() => string`
- `toString() => string` - Convert to a hex string.

### Buffer16

A class representing a 16 byte Buffer.

**Constructor**
```typescript
new Buffer16(buffer: Buffer)
```

**Properties**
- `buffer: Buffer` - The buffer containing the hash.
- `static SIZE: number` - The size of the hash in bytes.
- `static ZERO: Buffer16` - Buffer16 with value zero.

**Methods**
- `[custom]() => string`
- `equals(hash: Buffer16) => boolean` - Checks if this hash and another hash are equal.
- `static fromBigInt(hash: bigint) => Buffer16` - Creates a Buffer16 from a bigint.
- `static fromBuffer(buffer: Buffer<ArrayBufferLike> | BufferReader) => Buffer16` - Creates a Buffer16 from a buffer.
- `static fromField(hash: Fr) => Buffer16`
- `static fromNumber(num: number) => Buffer16` - Converts a number into a Buffer16 object.
- `static fromString(str: string) => Buffer16` - Converts a hex string into a Buffer16 object.
- `isZero() => boolean` - Returns true if this hash is zero.
- `static random() => Buffer16` - Generates a random Buffer16.
- `toBigInt() => bigint` - Convert this hash to a big int.
- `toBuffer() => Buffer<ArrayBufferLike>` - Returns the raw buffer of the hash.
- `toJSON() => string`
- `toString() => string` - Convert this hash to a hex string.

### Buffer32

A branded 32-byte buffer.

Extends: `BaseBuffer32`

**Constructor**
```typescript
new Buffer32(buffer: Buffer)
```

**Properties**
- `buffer: Buffer` - The buffer containing the data.
- `static SIZE: number` - The size of the buffer in bytes.
- `static ZERO: Buffer32` - Buffer32 with value zero.

**Methods**
- `[custom]() => string`
- `equals(hash: BaseBuffer32) => boolean` - Checks if this and another buffer are equal.
- `static fromBigInt(hash: bigint) => Buffer32` - Creates a Buffer32 from a bigint.
- `static fromBuffer(buffer: Buffer<ArrayBufferLike> | BufferReader) => Buffer32` - Creates a Buffer32 from a buffer.
- `static fromBuffer28(buffer: Buffer) => Buffer32` - Converts from a buffer of 28 bytes.
- `static fromField(hash: Fr) => Buffer32`
- `static fromNumber(num: number) => Buffer32` - Converts a number into a Buffer32 object.
- `static fromString(str: string) => Buffer32` - Converts a string into a Buffer32 object.
- `isZero() => boolean` - Returns true if all bytes are zero.
- `static random() => Buffer32` - Generates a random Buffer32.
- `toBigInt() => bigint` - Convert to a big int.
- `toBuffer() => Buffer<ArrayBufferLike>` - Returns the raw buffer.
- `toJSON() => string`
- `toString() => string` - Convert to a hex string.

### BufferReader

The BufferReader class provides a utility for reading various data types from a buffer. It supports reading numbers, booleans, byte arrays, Fr and Fq field elements, vectors, arrays, objects, strings, and maps. It maintains an internal index to keep track of the current reading position in the buffer. Usage: Create a new instance of BufferReader with a buffer and an optional offset. Use the provided methods to read desired data types from the buffer. The reading methods automatically advance the internal index.

**Constructor**
```typescript
new BufferReader(buffer: Buffer, offset: number)
```

**Methods**
- `static asReader(bufferOrReader: Buffer<ArrayBufferLike> | Uint8Array<ArrayBufferLike> | BufferReader) => BufferReader` - Creates a BufferReader instance from either a Buffer or an existing BufferReader. If the input is a Buffer, it creates a new BufferReader with the given buffer. If the input is already a BufferReader, it returns the input unchanged.
- `getLength() => number` - Get the length of the reader's buffer.
- `isEmpty() => boolean` - Returns true if the underlying buffer has been consumed completely.
- `peekBytes(n?: number) => Buffer` - Returns a Buffer containing the next n bytes from the current buffer without modifying the reader's index position. If n is not provided or exceeds the remaining length of the buffer, it returns all bytes from the current position till the end of the buffer.
- `readArray<T, N extends number>(size: N, itemDeserializer: { fromBuffer: (reader: BufferReader) => T }) => Tuple<T, N>` - Read an array of a fixed size with elements of type T from the buffer. The 'itemDeserializer' object should have a 'fromBuffer' method that takes a BufferReader instance as input, and returns an instance of the desired deserialized data type T. This method will call the 'fromBuffer' method for each element in the array and return the resulting array.
- `readBigInt() => bigint` - Alias for readUInt256
- `readBoolean() => boolean` - Reads and returns the next boolean value from the buffer. Advances the internal index by 1, treating the byte at the current index as a boolean value. Returns true if the byte is non-zero, false otherwise.
- `readBuffer(maxSize?: number) => Buffer` - Reads a buffer from the current position of the reader and advances the index. The method first reads the size (number) of bytes to be read, and then returns a Buffer with that size containing the bytes. Useful for reading variable-length binary data encoded as (size, data) format.
- `readBufferArray(size: number) => Buffer<ArrayBufferLike>[]` - Read a variable sized Buffer array where elements are represented by length + data. The method consecutively looks for a number which is the size of the proceeding buffer, then reads the bytes until it reaches the end of the reader's internal buffer. NOTE: if `size` is not provided, this will run to the end of the reader's buffer.
- `readBytes(n: number) => Buffer` - Reads a specified number of bytes from the buffer and returns a new Buffer containing those bytes. Advances the reader's index by the number of bytes read. Throws an error if there are not enough bytes left in the buffer to satisfy the requested number of bytes.
- `readInt256() => bigint` - Reads a 256-bit signed integer (two's complement) from the buffer at the current index position. Updates the index position by 32 bytes after reading the number.
- `readMap<T>(deserializer: { fromBuffer: (reader: BufferReader) => T }) => {}` - Reads and constructs a map object from the current buffer using the provided deserializer. The method reads the number of entries in the map, followed by iterating through each key-value pair. The key is read as a string, while the value is obtained using the passed deserializer's `fromBuffer` method. The resulting map object is returned, containing all the key-value pairs read from the buffer.
- `readNumber() => number` - Reads a 32-bit unsigned integer from the buffer at the current index position. Updates the index position by 4 bytes after reading the number.
- `readNumbers<N extends number>(count: N) => Tuple<number, N>` - Reads `count` 32-bit unsigned integers from the buffer at the current index position.
- `readNumberVector() => number[]` - Reads a vector of numbers from the buffer and returns it as an array of numbers. The method utilizes the 'readVector' method, passing a deserializer that reads numbers.
- `readObject<T>(deserializer: { fromBuffer: (reader: BufferReader) => T }) => T` - Reads a serialized object from a buffer and returns the deserialized object using the given deserializer.
- `readString(maxSize?: number) => string` - Reads a string from the buffer and returns it. The method first reads the size of the string, then reads the corresponding number of bytes from the buffer and converts them to a string.
- `readToEnd() => Buffer` - Reads until the end of the buffer.
- `readUInt128() => bigint` - Reads a 128-bit unsigned integer from the buffer at the current index position. Updates the index position by 16 bytes after reading the number. Assumes the number is stored in big-endian format.
- `readUInt16() => number` - Reads a 16-bit unsigned integer from the buffer at the current index position. Updates the index position by 2 bytes after reading the number.
- `readUInt256() => bigint` - Reads a 256-bit unsigned integer from the buffer at the current index position. Updates the index position by 32 bytes after reading the number. Assumes the number is stored in big-endian format.
- `readUint256Vector() => bigint[]` - Reads a vector of 256-bit unsigned integers from the buffer and returns it as an array of bigints. The method utilizes the 'readVector' method, passing a deserializer that reads bigints.
- `readUInt64() => bigint` - Reads a 256-bit unsigned integer from the buffer at the current index position. Updates the index position by 32 bytes after reading the number. Assumes the number is stored in big-endian format.
- `readUInt8() => number` - Reads a 8-bit unsigned integer from the buffer at the current index position. Updates the index position by 1 byte after reading the number.
- `readUint8Array() => Uint8Array` - Reads a buffer from the current position of the reader and advances the index. The method first reads the size (number) of bytes to be read, and then returns a Buffer with that size containing the bytes. Useful for reading variable-length binary data encoded as (size, data) format.
- `readVector<T>(itemDeserializer: { fromBuffer: (reader: BufferReader) => T }, maxSize?: number) => T[]` - Reads a vector of fixed size from the buffer and deserializes its elements using the provided itemDeserializer object. The 'itemDeserializer' object should have a 'fromBuffer' method that takes a BufferReader instance and returns the deserialized element. The method first reads the size of the vector (a number) from the buffer, then iterates through its elements, deserializing each one using the 'fromBuffer' method of 'itemDeserializer'.
- `readVectorUint8Prefix<T>(itemDeserializer: { fromBuffer: (reader: BufferReader) => T }) => T[]` - Reads a vector of fixed size from the buffer and deserializes its elements using the provided itemDeserializer object. The 'itemDeserializer' object should have a 'fromBuffer' method that takes a BufferReader instance and returns the deserialized element. The method first reads the size of the vector (a number) from the buffer, then iterates through its elements, deserializing each one using the 'fromBuffer' method of 'itemDeserializer'.
- `remainingBytes() => number` - Gets bytes remaining to be read from the buffer.

### BufferSink

A growable, append-only binary sink backed by a single `ArrayBuffer`. It exists to replace the recursive `toBuffer()` chain — which allocates a `Buffer` at every node and `Buffer.concat`s at every level — with one buffer that the whole object graph streams into and that is sliced exactly once at the root. Encodings are big-endian, matching `serializeToBuffer` byte-for-byte. The migration contract is the optional-sink `toBuffer`: ```ts toBuffer(): Buffer; toBuffer(sink: BufferSink): void; toBuffer(sink?: BufferSink): Buffer | void { if (!sink) return BufferSink.serialize(this); // own a sink, fill it, slice once serializeToSink(sink, this.a, this.b, this.c); // stream into the caller's sink } ``` When a sink is passed it writes and returns `undefined`; otherwise it returns its own buffer. Nodes that have not been migrated keep their plain `toBuffer(): Buffer` and are folded in via the return-value fallback in serializeToSink, so the tree stays valid at every step of an incremental migration. Performance note: bigints are written via `DataView.setBigUint64` limbs (writeBigInt, writeField), NOT a per-byte shift loop. The limb form is ~16x faster than the legacy hex round-trip on field-heavy structures, and faster than the legacy path at every width — a naive per-byte shift loop is actually the slowest option, since each byte allocates a fresh BigInt. See the spike benchmark.

**Constructor**
```typescript
new BufferSink(initialCapacity: number)
```

**Properties**
- `length: unknown`

**Methods**
- `asUint8Array() => Uint8Array` - A zero-copy view of the written region. Valid only until the next write (which may reallocate).
- `reset() => void` - Reset the write cursor without releasing the backing buffer. Lets the same sink be reused across many serializations without reallocating — the per-call cost drops to the bytes written (no `new ArrayBuffer`). Any `Buffer` previously returned by toBuffer is a fresh copy and remains valid; any view from asUint8Array aliases the buffer and is invalidated.
- `static serialize(obj: {}, initialCapacity?: number) => Buffer` - Serialize a migrated value into a fresh sink and return the single resulting buffer. This is the no-sink branch of every migrated `toBuffer`: one allocation, one slice, only at the root.
- `toBuffer() => Buffer` - Copy the written region into a freshly allocated `Buffer`. The single allocation of the whole serialization.
- `writeBigInt(value: bigint, width: number) => void` - Append a non-negative bigint as a big-endian unsigned integer of `width` bytes (default 32), matching `serializeBigInt` / `toBufferBE`. Every width is written limb-wise via `setBigUint64` rather than the legacy per-byte BigInt shift loop — that loop allocated a fresh BigInt per byte and benchmarked as the *slowest* option (slower even than the legacy hex round-trip); the limb form is faster at every width. The bulk of the value is written as 64-bit big-endian limbs from the least-significant tail upward, and a final `width % 8` (at most 7) high bytes that don't fill a whole limb are written individually. The common widths (8/16/32) are exact multiples of 8, so they take the pure-limb path with no remainder. `width === 32` keeps its own straight-line four-limb form (shared with writeField) since it is the `Fr`/`Fq`/Chonk-proof hot path and the unrolled body is marginally faster than the loop.
- `writeBool(value: boolean) => void` - Append a single byte (0/1) for a boolean, matching `boolToBuffer`.
- `writeBytes(bytes: Uint8Array) => void` - Append raw bytes verbatim (no length prefix), matching how a `Buffer`/`Uint8Array` is serialized inline.
- `writeField(value: bigint) => void` - Append a 32-byte (256-bit) big-endian non-negative bigint. Specialized form of writeBigInt with no width parameter and no width-branch, so V8 can inline the four `setBigUint64` limb writes without the wider branchy form's instability. This is the Fr/Fq leaf hot path; prefer it over `writeBigInt(value, 32)` in callers that always serialize 32-byte fields.
- `writeFields(fields: readonly {}[]) => void` - Append an array of field elements (or any objects exposing `toBigInt(): bigint`) as a contiguous sequence of 32-byte big-endian limbs. Iterates inline — no per-element `toBuffer` dispatch and no per-element function-call indirection through the generic sinkable dispatcher. Use this in classes that hold large flat field arrays (e.g. the 1632-element ChonkProof field list).
- `writeNumber(value: number) => void` - Append a big-endian unsigned 32-bit integer, matching `numToUInt32BE`.
- `writeString(value: string) => void` - Append a string as a 4-byte big-endian length prefix followed by its UTF-8 bytes, matching the string case.
- `writeUInt16(value: number) => void` - Append a big-endian unsigned 16-bit integer.
- `writeUInt64(value: bigint) => void` - Append a big-endian unsigned 64-bit integer, matching `bigintToUInt64BE`.
- `writeUInt8(value: number) => void` - Append an unsigned 8-bit integer.

### DateProvider

Returns current datetime.

**Constructor**
```typescript
new DateProvider()
```

**Methods**
- `now() => number`
- `nowAsDate() => Date`
- `nowInSeconds() => number`

### EthAddress

Represents an Ethereum address as a 20-byte buffer and provides various utility methods for converting between different representations, generating random addresses, validating checksums, and comparing addresses. EthAddress can be instantiated using a buffer or string, and can be serialized/deserialized from a buffer or BufferReader.

**Constructor**
```typescript
new EthAddress(buffer: Buffer)
```

**Properties**
- `static schema: unknown`
- `static SIZE_IN_BYTES: number` - The size of an Ethereum address in bytes.
- `static ZERO: EthAddress` - Represents a zero Ethereum address with 20 bytes filled with zeros.

**Methods**
- `[custom]() => string`
- `static areEqual(a: string | EthAddress, b: string | EthAddress) => boolean`
- `static checkAddressChecksum(address: string) => boolean` - Checks if the given Ethereum address has a valid checksum. The input 'address' should be prefixed with '0x' or not, and have exactly 40 hex characters. Returns true if the address has a valid checksum, false otherwise.
- `equals(rhs: EthAddress) => boolean` - Checks whether the given EthAddress instance is equal to the current instance. Equality is determined by comparing the underlying byte buffers of both instances.
- `static fromBuffer(buffer: Buffer<ArrayBufferLike> | BufferReader) => EthAddress` - Deserializes from a buffer or reader, corresponding to a write in cpp.
- `static fromField(fr: Fr) => EthAddress` - Converts a field to a eth address.
- `static fromFields(fields: Fr[] | FieldReader) => EthAddress`
- `static fromNumber(num: number | bigint) => EthAddress` - Converts a number into an address. Useful for testing.
- `static fromPlainObject(obj: any) => EthAddress` - Creates an EthAddress from a plain object without Zod validation. This method is optimized for performance and skips validation, making it suitable for deserializing trusted data (e.g., from C++ via MessagePack). Handles buffers (20 or 32 bytes), strings, or existing instances.
- `static fromString(address: string) => EthAddress` - Creates an EthAddress instance from a valid Ethereum address string. The input 'address' can be either in checksum format or lowercase, and it can be prefixed with '0x'. Throws an error if the input is not a valid Ethereum address.
- `static isAddress(address: string) => boolean` - Determines if the given string represents a valid Ethereum address. A valid address should meet the following criteria: 1. Contains exactly 40 hex characters (excluding an optional '0x' prefix). 2. Is either all lowercase, all uppercase, or has a valid checksum based on EIP-55.
- `isZero() => boolean` - Checks if the EthAddress instance represents a zero address. A zero address consists of 20 bytes filled with zeros and is considered an invalid address.
- `static random() => EthAddress` - Create a random EthAddress instance with 20 random bytes. This method generates a new Ethereum address with a randomly generated set of 20 bytes. It is useful for generating test addresses or unique identifiers.
- `toBuffer() => Buffer<ArrayBufferLike>` - Returns a 20-byte buffer representation of the Ethereum address.
- `toBuffer32() => Buffer<ArrayBuffer>` - Returns a 32-byte buffer representation of the Ethereum address, with the original 20-byte address occupying the last 20 bytes and the first 12 bytes being zero-filled. This format is commonly used in smart contracts when handling addresses as 32-byte values.
- `static toChecksumAddress(address: string) => string` - Converts an Ethereum address to its checksum format. The input 'address' should be prefixed with '0x' or not, and have exactly 40 hex characters. The checksum format is created by capitalizing certain characters in the hex string based on the hash of the lowercase address. Throws an error if the input address is invalid.
- `toChecksumString() => string` - Returns the Ethereum address as a checksummed string. The output string will have characters in the correct upper or lowercase form, according to EIP-55. This provides a way to verify if an address is typed correctly, by checking the character casing.
- `toField() => Fr` - Returns a new field with the same contents as this EthAddress.
- `toJSON() => string`
- `toString() => string` - Converts the Ethereum address to a hex-encoded string. The resulting string is prefixed with '0x' and has exactly 40 hex characters. This method can be used to represent the EthAddress instance in the widely used hexadecimal format.

### FieldReader

The FieldReader class provides a utility for reading various data types from a field array. Usage: Create a new instance of FieldReader with an array of fields and an optional offset. Use the provided methods to read desired data types from the field array. The reading methods automatically advance the internal index.

**Constructor**
```typescript
new FieldReader(fields: Fr[], offset: number)
```

**Properties**
- `cursor: unknown`

**Methods**
- `static asReader(fields: Fr[] | FieldReader) => FieldReader` - Creates a FieldReader instance from either a field array or an existing FieldReader.
- `isFinished() => boolean` - Returns whether the reader has finished reading all fields.
- `peekField() => Fr` - Peeks at the next field without advancing the cursor.
- `readArray<T, N extends number>(size: N, itemDeserializer: { fromFields: (reader: FieldReader) => T }) => Tuple<T, N>` - Read an array of a fixed size with elements of type T from the field array. The 'itemDeserializer' object should have a 'fromFields' method that takes a FieldReader instance as input, and returns an instance of the desired deserialized data type T. This method will call the 'fromFields' method for each element in the array and return the resulting array.
- `readBoolean() => boolean` - Reads and returns the next boolean value from the field array. Advances the internal index by 1, treating the field at the current index as a boolean value. Returns true if the field is non-zero, false otherwise. Throw if the value is not 0 or 1.
- `readField() => Fr` - Reads a single field from the array.
- `readFieldArray<N extends number>(size: N) => Tuple<Fr, N>` - Read an array of a fixed size field array.
- `readFq() => Fq` - Reads a Fq from the array.
- `readObject<T>(deserializer: { fromFields: (reader: FieldReader) => T }) => T` - Reads a serialized object from a field array and returns the deserialized object using the given deserializer.
- `readU32() => number` - Reads a 32-bit unsigned integer from the field array at the current index position. Updates the index position by 1 after reading the number. Throw if the value is greater than 2 ** 32.
- `readU64() => bigint` - Reads a 64-bit unsigned integer from the field array at the current index position. Updates the index position by 1 after reading the number. Throw if the value is greater than 2 ** 64.
- `remainingFields() => number`
- `skip(n: number) => void` - Skips the next n fields.

### InterruptError

Represents an error thrown when an operation is interrupted unexpectedly. This custom error class extends the built-in Error class in JavaScript and can be used to handle cases where a process or task is terminated before completion.

Extends: `Error`

**Constructor**
```typescript
new InterruptError(message?: string)
```

**Properties**
- `readonly name: "InterruptError"`

### InterruptibleSleep

InterruptibleSleep is a utility class that allows you to create an interruptible sleep function. The sleep function can be interrupted at any time by calling the `interrupt` method, which can also specify whether the sleep should throw an error or just return. This is useful when you need to terminate long-running processes or perform cleanup tasks in response to external events.

**Constructor**
```typescript
new InterruptibleSleep()
```

**Methods**
- `interrupt(sleepShouldThrow: boolean) => void` - Interrupts the current sleep operation and optionally throws an error if specified. By default, when interrupted, the sleep operation will resolve without throwing. If 'sleepShouldThrow' is set to true, the sleep operation will throw an InterruptError instead.
- `sleep(ms: number) => Promise<void>` - Sleep for a specified amount of time in milliseconds. The sleep function will pause the execution of the current async function for the given time period, allowing other tasks to run before resuming.

### LruMap

A bounded key-value map with Least Recently Used (LRU) eviction. Both get and set count as an access and refresh the entry's recency, so entries that are actively used stay in the map longest. Uses a doubly-linked list for O(1) ordering and a Map for O(1) lookup. Head = least recent, tail = most recent.

**Constructor**
```typescript
new LruMap(maxSize: number)
```

**Properties**
- `size: unknown`

**Methods**
- `clear() => void` - Removes all entries from the map.
- `delete(key: K) => boolean` - Removes the entry for the key, returning true if it was present.
- `get(key: K) => V | undefined` - Returns the value for the key, or undefined if absent. Refreshes the entry's recency so it becomes the most recently used.
- `has(key: K) => boolean` - Returns true if the key is present, without refreshing its recency.
- `set(key: K, value: V) => void` - Stores a value for the key, refreshing its recency. If the key already exists, overwrites the value. If the map is at capacity, evicts the least recently used entry.

### LruSet

A bounded set with Least Recently Used (LRU) eviction. Both has and add count as an access and refresh the entry's recency, so items that are actively checked stay in the set longest. Uses a doubly-linked list for O(1) ordering and a Map for O(1) lookup. Head = least recent, tail = most recent.

**Constructor**
```typescript
new LruSet(maxSize: number)
```

**Properties**
- `size: unknown`

**Methods**
- `add(item: T) => void` - Adds an item to the set. If the item already exists, refreshes its recency. If the set is at capacity, evicts the least recently used item.
- `clear() => void` - Removes all entries from the set.
- `has(item: T) => boolean` - Returns true if the item is in the set. Refreshes the item's recency so it becomes the most recently used.

### ManualDateProvider

A date provider for tests that only advances time via explicit advanceTime() calls. Unlike TestDateProvider, this does NOT track real time progression - time is completely frozen until explicitly advanced. This eliminates flakiness from tests taking varying amounts of real time to execute.

Extends: `DateProvider`

**Constructor**
```typescript
new ManualDateProvider(initialTimeMs: number)
```

**Methods**
- `advanceTime(seconds: number) => void` - Advances the time by the given number of seconds.
- `advanceTimeMs(ms: number) => void` - Advances the time by the given number of milliseconds.
- `now() => number`
- `nowAsDate() => Date`
- `nowInSeconds() => number`
- `setTime(timeMs: number) => void` - Sets the current time to the given timestamp in milliseconds.

### NoRetryError

An error that indicates that the operation should not be retried.

Extends: `Error`

**Constructor**
```typescript
new NoRetryError(message?: string)
```

### RetryableError

An error caused by the environment rather than by the request: a process that died or could not be started, or a failed system call. Retrying may succeed. Satisfies isRetryableError.

Extends: `Error`

**Constructor**
```typescript
new RetryableError(message?: string)
```

**Properties**
- `readonly name: "RetryableError"`
- `readonly retry: true`

### SecretValue

A class wrapping a secret value to protect it from accidently being leaked in logs

**Constructor**
```typescript
new SecretValue(value: T, redactedValue: string)
```

**Methods**
- `[custom]() => string`
- `getValue() => T` - Returns the wrapped value
- `static schema<O>(valueSchema: ZodType<O, any>) => ZodType<SecretValue<O>, any>` - Returns a Zod schema
- `toJSON() => string` - Returns a redacted string representation of the value
- `toString() => string` - Returns a redacted string representation of the value

### TestDateProvider

Returns current datetime and allows to override it.

Extends: `DateProvider`

**Constructor**
```typescript
new TestDateProvider(logger: Logger)
```

**Methods**
- `advanceTime(seconds: number) => void` - Advances the time by the given number of seconds.
- `now() => number`
- `nowAsDate() => Date`
- `nowInSeconds() => number`
- `reset() => void` - Resets the time back to real time (offset = 0).
- `setTime(timeMs: number) => void`

### TimeoutError

An error thrown when an action times out.

Extends: `Error`

**Constructor**
```typescript
new TimeoutError(message?: string)
```

**Properties**
- `readonly name: "TimeoutError"`

### Timer

Timer class to measure time intervals in milliseconds and seconds. Upon instantiation, it stores the current timestamp as the starting point. The 'ms()' method returns the elapsed time in milliseconds, while the 's()' method returns the elapsed time in seconds.

**Constructor**
```typescript
new Timer()
```

**Methods**
- `ms() => number` - Returns the elapsed time in milliseconds since the Timer instance was created. Provides a simple and convenient way to measure the time duration between two events or monitor performance of specific code sections.
- `s() => number` - Returns the time elapsed since the Timer instance was created, in seconds. The value is calculated by subtracting the initial start time from the current time and dividing the result by 1000 to convert milliseconds to seconds.
- `us() => number` - Return microseconds.

### TypeRegistry

Register a class here that has a toJSON method that returns: ``` { "type": "ExampleClassName", "value": <result of ExampleClassName.toString()> } ``` and has an e.g. ExampleClassName.fromString(string) method. This means you can then easily serialize/deserialize the type using JSON.stringify and JSON.parse.

**Constructor**
```typescript
new TypeRegistry()
```

**Methods**
- `static getConstructor(typeName: string) => Deserializable | undefined`
- `static register(typeName: string, constructor: Deserializable) => void`

## Interfaces

### ConfigMapping

**Properties**
- `defaultValue?: T`
- `deprecatedFallback?: { env: EnvVar; message?: string; transform?: (value: string) => string }[]` - List of deprecated env vars that are still supported but will log a warning. These should also be included in the fallback array for parsing.
- `description: string`
- `env?: EnvVar`
- `fallback?: EnvVar[]`
- `isBoolean?: boolean`
- `parseEnv?: (val: string) => T` - Parse an env-var string into `T`. Throws on invalid input.
- `printDefault?: (val: any) => string`

### Fq

Fq field class.

Extends: `BaseField`

**Properties**
- `hi: unknown`
- `lo: unknown`
- `size: unknown`
- `value: unknown`

**Methods**
- `[custom]() => string`
- `add(rhs: Fq) => Fq`
- `cmp(rhs: BaseField) => -1 | 0 | 1`
- `equals(rhs: BaseField) => boolean`
- `isEmpty() => boolean`
- `isZero() => boolean`
- `lt(rhs: BaseField) => boolean`
- `modulus() => bigint`
- `sqrt() => Promise<Fq | null>` - Computes a square root of the field element.
- `toBigInt() => bigint`
- `toBool() => boolean`
- `toBuffer() => Buffer` - Converts the bigint to a Buffer. With a sink, streams the 32 big-endian bytes straight in (no allocation) and returns undefined; without one, returns a freshly allocated buffer.
- `toField() => Fq`
- `toFields() => Fr[]`
- `toFriendlyJSON() => string`
- `toJSON() => string`
- `toNumber() => number` - Converts this field to a number. Throws if the underlying value is greater than MAX_SAFE_INTEGER.
- `toNumberUnsafe() => number` - Converts this field to a number. May cause loss of precision if the underlying value is greater than MAX_SAFE_INTEGER.
- `toShortString() => string`
- `toString() => string`

### Fr

Fr field class.

Extends: `BaseFr`

**Properties**
- `size: unknown`
- `value: unknown`

**Methods**
- `[custom]() => string`
- `add(rhs: Fr) => Fr` - Arithmetic
- `cmp(rhs: BaseField) => -1 | 0 | 1`
- `div(rhs: Fr) => Fr`
- `ediv(rhs: Fr) => Fr`
- `equals(rhs: BaseField) => boolean`
- `isEmpty() => boolean`
- `isZero() => boolean`
- `lt(rhs: BaseField) => boolean`
- `modulus() => bigint`
- `mul(rhs: Fr) => Fr`
- `negate() => Fr`
- `sqrt() => Promise<Fr | null>` - Computes a square root of the field element.
- `square() => Fr`
- `sub(rhs: Fr) => Fr`
- `toBigInt() => bigint`
- `toBool() => boolean`
- `toBuffer() => Buffer` - Converts the bigint to a Buffer. With a sink, streams the 32 big-endian bytes straight in (no allocation) and returns undefined; without one, returns a freshly allocated buffer.
- `toField() => Fr`
- `toFriendlyJSON() => string`
- `toJSON() => string`
- `toNumber() => number` - Converts this field to a number. Throws if the underlying value is greater than MAX_SAFE_INTEGER.
- `toNumberUnsafe() => number` - Converts this field to a number. May cause loss of precision if the underlying value is greater than MAX_SAFE_INTEGER.
- `toShortString() => string`
- `toString() => string`

### FromBuffer

A deserializer

**Methods**
- `fromBuffer(buffer: Buffer) => T` - Deserializes an object from a buffer

### Point

Represents a Point on an elliptic curve with x and y coordinates. The Point class provides methods for creating instances from different input types, converting instances to various output formats, and checking the equality of points. Clean up this class.

**Properties**
- `readonly isInfinite: boolean` - Whether the point is at infinity
- `readonly kind: "point"` - Used to differentiate this class from AztecAddress
- `readonly x: Fr` - The point's x coordinate
- `readonly y: Fr` - The point's y coordinate

**Methods**
- `equals(rhs: Point) => boolean` - Check if two Point instances are equal by comparing their buffer values. Returns true if the buffer values are the same, and false otherwise.
- `isOnCurve() => boolean`
- `isZero() => boolean`
- `toBigInts() => { x: bigint; y: bigint }` - Returns the contents of the point as BigInts.
- `toBuffer() => Buffer<ArrayBufferLike>` - Converts the Point instance to a Buffer representation of the coordinates.
- `toCompressedBuffer() => Buffer<ArrayBufferLike>` - Converts the Point instance to a compressed Buffer representation of the coordinates.
- `toFields() => Fr[]` - Returns the contents of the point as an array of 2 fields.
- `toJSON() => string`
- `toNoirStruct() => { x: Fr; y: Fr }`
- `toShortString() => string` - Generate a short string representation of the Point instance. The returned string includes the first 10 and last 4 characters of the full string representation, with '...' in between to indicate truncation. This is useful for displaying or logging purposes when the full string representation may be too long.
- `toString() => string` - Convert the Point instance to a hexadecimal string representation. The output string is prefixed with '0x' and consists of exactly 128 hex characters, representing the concatenated x and y coordinates of the point.
- `toWrappedNoirStruct() => { inner: { x: Fr; y: Fr } }`
- `toXAndSign() => []` - Returns the x coordinate and the sign of the y coordinate.

### TypedEventEmitter

Type-safe Event Emitter type

**Methods**
- `emit<K extends string | number | symbol>(event: K, ...args: Parameters<TEventMap[K]>) => boolean`
- `off<K extends string | number | symbol>(event: K, listener: TEventMap[K]) => this`
- `on<K extends string | number | symbol>(event: K, listener: TEventMap[K]) => this`
- `once<K extends string | number | symbol>(event: K, listener: TEventMap[K]) => this`
- `removeAllListeners<K extends string | number | symbol>(event: K) => this`
- `removeListener<K extends string | number | symbol>(event: K, listener: TEventMap[K]) => this`

## Functions

### add
```typescript
function add(sn: SlotNumber, increment: number) => SlotNumber
```

### addLogBindingsHandler
```typescript
function addLogBindingsHandler(handler: LogBindingsHandler) => void
```

### addLogDataHandler
```typescript
function addLogDataHandler(handler: LogDataHandler) => void
```

### applyStringFormatting
```typescript
function applyStringFormatting(formatStr: string, args: Printable[]) => string
```
Format a debug string filling in `'{0}'` entries with their corresponding values from the args array, amd `'{}'` with the whole array.

### areArraysEqual
```typescript
function areArraysEqual<T>(a: T[], b: T[], eq: (a: T, b: T) => boolean) => boolean
```
Returns whether two arrays are equal. The arrays are equal if they have the same length and all elements are equal.

### arrayNonEmptyLength
```typescript
function arrayNonEmptyLength<T>(arr: T[], isEmpty: (item: T) => boolean) => number
```
Returns the number of non-empty items in an array.

### arraySerializedSizeOfNonEmpty
```typescript
function arraySerializedSizeOfNonEmpty(arr: { isZero: () => boolean } | { isEmpty: () => boolean } & { toBuffer: () => Buffer }[]) => number
```
Returns the serialized size of all non-empty items in an array.

### assertLength
```typescript
function assertLength<T, N extends number>(array: T[], n: N) => Tuple<T, N>
```
Check an array size, and cast it to a tuple.

### assertRequired
```typescript
function assertRequired<T extends object>(obj: T) => Required<T>
```
Asserts all values in object are not undefined.

### backoffGenerator
```typescript
function backoffGenerator() => Generator<number, void, unknown>
```
Generates a backoff sequence for retrying operations with an increasing delay. The backoff sequence follows this pattern: 1, 1, 1, 2, 4, 8, 16, 32, 64, ... This generator can be used in combination with the `retry` function to perform retries with exponential backoff and capped at 64 seconds between attempts.

### bigintConfigHelper
```typescript
function bigintConfigHelper(defaultVal: bigint) => Pick<ConfigMapping<bigint>, "parseEnv" | "defaultValue">
```
Generates parseEnv and default values for a numerical config value.

### bigintToUInt128BE
```typescript
function bigintToUInt128BE(n: bigint, bufferSize: number) => Buffer<ArrayBufferLike>
```
Convert a bigint to a big-endian unsigned 128-bit integer Buffer.

### bigintToUInt64BE
```typescript
function bigintToUInt64BE(n: bigint, bufferSize: number) => Buffer<ArrayBuffer>
```
Convert a bigint to a big-endian unsigned 64-bit integer Buffer.

### boolToBuffer
```typescript
function boolToBuffer(value: boolean, bufferSize: number) => Buffer
```
Serializes a boolean to a buffer.

### boolToByte
```typescript
function boolToByte(b: boolean) => Buffer<ArrayBuffer>
```
Convert a boolean value to its corresponding byte representation in a Buffer of size 1. The function takes a boolean value and writes it into a new buffer as either 1 (true) or 0 (false). This method is useful for converting a boolean value into a binary format that can be stored or transmitted easily.

### booleanConfigHelper
```typescript
function booleanConfigHelper(defaultVal: boolean) => Required<Pick<ConfigMapping<boolean>, "parseEnv" | "defaultValue" | "isBoolean"> & { parseVal: (val: string) => boolean }>
```
Generates parseEnv and default values for a boolean config value.

### boundedRecord
```typescript
function boundedRecord<TKey extends $ZodRecordKey, TValue extends ZodTypeAny>(key: TKey, value: TValue, maxKeys: number) => ZodPipe<ZodCustom<object, object>, ZodRecord<TKey, TValue>>
```
Creates a record schema that rejects objects with more than `maxKeys` keys before parsing any entry. A record has no size bound zod checks up front, and a `.refine` on the record would only run after every entry was parsed. Input that is not a plain object skips the key count and is rejected by the record itself, so an array is never enumerated.

### bufferSchemaFor
```typescript
function bufferSchemaFor<TClass extends {}>(klazz: TClass, refinement?: (buf: Buffer) => boolean) => ZodType<unknown, string>
```
Creates a schema that accepts a base64 string and uses it to hydrate an instance.

### chunk
```typescript
function chunk<T>(items: T[], chunkSize: number) => T[][]
```
Splits the given iterable into chunks of the given size. Last chunk may be of smaller than the requested size.

### chunkBy
```typescript
function chunkBy<T, U>(items: T[], fn: (item: T) => U) => T[][]
```
Splits the given iterable into chunks based on the key returned by the given function. Items must be contiguous to be included in the same chunk.

### chunkWrapAround
```typescript
function chunkWrapAround<T>(items: T[], chunkSize: number) => T[][]
```
Splits the given array into chunks of the given size, wrapping around to the beginning if the last chunk would be smaller than the requested size. Returns empty array for empty input. Returns single chunk with all items if chunkSize <= 0.

### compact
```typescript
function compact<T extends object>(obj: T) => { [key: string]: unknown }
```
Returns a new object where all keys with undefined values have been removed.

### compactArray
```typescript
function compactArray<T>(arr: T | undefined[]) => T[]
```
Removes all undefined elements from the array.

### countWhile
```typescript
function countWhile<T>(collection: T[], predicate: (x: T) => boolean) => number
```
Counts how many items from the beginning of the array match the given predicate.

### createConsoleLogger
```typescript
function createConsoleLogger(prefix?: string) => LogFn
```
Creates a Logger function with an optional prefix for log messages. If a prefix is provided, the created logger will prepend it to each log message. If no prefix is provided, the default console.log will be returned.

### createLibp2pComponentLogger
```typescript
function createLibp2pComponentLogger(namespace: string, bindings?: LoggerBindings) => ComponentLogger
```
Creates a libp2p compatible logger that wraps our pino logger. This adapter implements the ComponentLogger interface required by libp2p.

### createLogger
```typescript
function createLogger(module: string, bindings?: LoggerBindings) => Logger
```

### createPinoChild
```typescript
function createPinoChild(module: string, bindings: LoggerBindings) => () => Logger<"verbose">
```
Creates a pino child logger with the current per-module filter level applied. Returns an accessor rather than the logger itself: every use must go through it so the child picks up levels changed via setLogLevel. Internal to the logging module: use createLogger unless a raw pino instance is required.

### deserializeBigInt
```typescript
function deserializeBigInt(buf: Buffer, offset: number, width: number) => { adv: number; elem: bigint }
```
Deserialize a big integer from a buffer, given an offset and width. Reads the specified number of bytes from the buffer starting at the offset, converts it to a big integer, and returns the deserialized result along with the number of bytes read (advanced).

### deserializeBool
```typescript
function deserializeBool(buf: Buffer, offset: number) => { adv: number; elem: number }
```
Deserialize a boolean value from a given buffer at the specified offset. Reads a single byte at the provided offset in the buffer and returns the deserialized boolean value along with the number of bytes read (adv).

### deserializeField
```typescript
function deserializeField(buf: Buffer, offset: number) => { adv: number; elem: Buffer<ArrayBuffer> }
```
Deserialize the 256-bit number at address `offset`.

### deserializeInt32
```typescript
function deserializeInt32(buf: Buffer, offset: number) => { adv: number; elem: number }
```
Deserialize a signed 32-bit integer from a buffer at the given offset. The input 'buf' should be a Buffer containing binary data, and 'offset' should be the position in the buffer where the signed 32-bit integer starts. Returns an object with both the deserialized integer (elem) and the number of bytes advanced in the buffer (adv, always equal to 4).

### deserializeSignedBigInt
```typescript
function deserializeSignedBigInt(buf: Buffer, offset: number, width: number) => { adv: number; elem: bigint }
```
Deserialize a signed BigInt from a buffer (two's complement).

### deserializeUInt32
```typescript
function deserializeUInt32(buf: Buffer, offset: number) => { adv: number; elem: number }
```
Deserialize a 4-byte unsigned integer from a buffer, starting at the specified offset. The deserialization reads 4 bytes from the given buffer and converts it into a number. Returns an object containing the deserialized unsigned integer and the number of bytes advanced (4).

### elapsed
```typescript
function elapsed<T>(fn: Promise<T> | () => T | Promise<T>) => Promise<[]>
```
Measures the elapsed execution time of a function call or promise once it is awaited.

### elapsedSync
```typescript
function elapsedSync<T>(fn: () => T) => []
```
Measures the elapsed execution time of a synchronous function call once it is awaited.

### enumConfigHelper
```typescript
function enumConfigHelper<T extends string>(values: T[], defaultValue: NoInfer<T>) => Pick<ConfigMapping<T>, "parseEnv" | "defaultValue">
```
Generates parseEnv for an enum-like config value.

### execWithSignal
```typescript
function execWithSignal<T>(fn: (signal: AbortSignal) => Promise<T>, signal: AbortSignal, errorFn: (signal: AbortSignal) => Error) => Promise<T>
```
Executes a function until it completes or the given signal aborts. On abort, rejects with the error from `errorFn`, or with what `errorFn` throws. That error wins over a rejection from an abort handler that `fn` adds to `signal`, since those handlers run after this function's own.

### executeTimeout
```typescript
function executeTimeout<T>(fn: (signal: AbortSignal) => Promise<T>, timeout: number, errorOrFnName?: string | () => Error) => Promise<T>
```
Executes a function with a timeout. Use this instead of `Promise.race` against a `setTimeout` promise. On timeout the returned promise rejects, but `fn` keeps running unless it honours the `AbortSignal` it receives, so pass the signal on to anything that accepts one (e.g. `fetch`). Once `fn` settles, the timeout has no further effect: the signal never aborts and the error factory does not run.

### filterAsync
```typescript
function filterAsync<T>(arr: T[], fn: (item: T) => Promise<boolean>) => Promise<T[]>
```
Filters an array with an async predicate. Fires all predicate promises in parallel.

### floatConfigHelper
```typescript
function floatConfigHelper(defaultVal: number, validationFn?: (val: number) => void) => Pick<ConfigMapping<number>, "parseEnv" | "defaultValue">
```
Generates parseEnv and default values for a floating-point config value. The default is used only when the environment variable is unset or empty. A set-but-invalid value (not a finite number) throws rather than silently falling back to the default.

### formatLogLevelSpec
```typescript
function formatLogLevelSpec(defaultLevel: "silent" | "fatal" | "error" | "warn" | "info" | "verbose" | "debug" | "trace", filters: LogFilters) => string
```
Renders a default level and per-module filters into the `LOG_LEVEL` env var format. Inverse of parseLogLevelEnvVar: parsing the returned string yields the same level and filters.

### formatLogMessage
```typescript
function formatLogMessage(log: LogObject, messageKey: string) => string
```
Formats a log message with per-actor coloring. Actor, module, and instanceId share the same color.

### from2Fields
```typescript
function from2Fields(field1: Fr, field2: Fr) => Buffer
```
Reconstructs the original 32 bytes of data from 2 field elements.

### fromBigInt
```typescript
function fromBigInt(value: bigint) => SlotNumber
```

### fromEntries
```typescript
function fromEntries<T extends readonly readonly [][]>(entries: T) => { [key: string]: unknown }
```
Equivalent to Object.fromEntries but preserves types.

### fromFieldsTuple
```typescript
function fromFieldsTuple(fields: []) => Buffer
```

### fromString
```typescript
function fromString(value: string) => SlotNumber
```

### getActiveNetworkName
```typescript
function getActiveNetworkName(name?: string) => NetworkNames
```

### getActorColor
```typescript
function getActorColor(actor: string) => Color
```
Returns the color function assigned to a given actor, assigning a new one if needed.

### getConfigFromMappings
```typescript
function getConfigFromMappings<T>(configMappings: ConfigMappingsType<T>) => T
```

### getDefaultConfig
```typescript
function getDefaultConfig<T>(configMappings: ConfigMappingsType<T>) => T
```
Extracts the default configuration values from the given configuration mappings.

### getEntries
```typescript
function getEntries<T extends Record<PropertyKey, unknown>>(obj: T) => { [key: string]: unknown }[keyof T][]
```
Equivalent to Object.entries but preserves types.

### getErrorCause
```typescript
function getErrorCause<T extends Error>(err: unknown, errorClass: (...args: any[]) => T) => T | undefined
```
Returns the first error in the cause chain matching the given error class.

### getKeys
```typescript
function getKeys<T extends object>(obj: T) => keyof T[]
```
Equivalent to Object.keys but preserves types.

### getLogLevel
```typescript
function getLogLevel() => string
```
Returns the current log level and per-module filters in the `LOG_LEVEL` env var format.

### getLogLevelFromFilters
```typescript
function getLogLevelFromFilters(filters: LogFilters, module: string) => "silent" | "fatal" | "error" | "warn" | "info" | "verbose" | "debug" | "trace" | undefined
```

### getSchemaParameters
```typescript
function getSchemaParameters<T extends ZodFunction<ZodTuple<any, any>, ZodTypeAny<unknown, unknown, $ZodTypeInternals<unknown, unknown>>>>(schema: T) => ZodTuple<any, any>
```
Returns the parameter tuple schema for an API method schema.

### getSchemaReturnType
```typescript
function getSchemaReturnType<T extends ZodFunction<ZodTuple<any, any>, ZodTypeAny<unknown, unknown, $ZodTypeInternals<unknown, unknown>>>>(schema: T) => ZodTypeAny<unknown, unknown, $ZodTypeInternals<unknown, unknown>>
```
Returns the return value schema for an API method schema.

### getValueFromEnvWithFallback
```typescript
function getValueFromEnvWithFallback<T>(env: EnvVar | undefined, parseFunc: (val: string) => T | undefined, defaultValue: T | undefined, fallback?: EnvVar[], deprecatedFallback?: { env: EnvVar; message?: string; transform?: (value: string) => string }[]) => T | undefined
```
Shared utility function to get a value from environment variables with fallback support. This can be used by both getConfigFromMappings and CLI utilities.

### hexSchemaFor
```typescript
function hexSchemaFor<TClass extends HexHydratable>(klazz: TClass, refinement?: (input: string) => boolean) => ZodType<HexInstanceOf<TClass>, string>
```
Creates a schema that accepts a hex string and uses it to hydrate an instance. Validation and hydration run in a single zod transform rather than a chain of refinements, since each extra zod layer is measurable when parsing thousands of field elements from a JSON-RPC response.

### isArrayEmpty
```typescript
function isArrayEmpty<T>(arr: T[], isEmpty: (item: T) => boolean) => boolean
```
Returns if an array is composed of empty items.

### isBooleanConfigValue
```typescript
function isBooleanConfigValue<T>(obj: T, key: keyof T) => boolean
```

### isDefined
```typescript
function isDefined<T>(value: T | undefined) => boolean
```
Is defined type guard

### isErrorClass
```typescript
function isErrorClass<T extends Error>(value: unknown, errorClass: (...args: any[]) => T) => boolean
```
Type guard for error classes

### isRetryableError
```typescript
function isRetryableError(err: unknown) => boolean
```
Whether a failure was environmental, and so may be retried: the process behind a call died, its connection broke, or it could not be started. The bare `retry` property is the contract, feature-detected rather than imported, so the same check holds across bb.js, ipc-runtime and ProvingError. An error without it failed for a reason retrying cannot fix.

### isSystemError
```typescript
function isSystemError(err: unknown) => boolean
```
Whether an error is a Node system error, one carrying `syscall` (such as ENOSPC or EMFILE): the machine failed rather than the request, so retrying may succeed. Checked structurally because errors from Node's own APIs can come from another realm and fail `instanceof Error`.

### isValid
```typescript
function isValid(value: unknown) => boolean
```

### isValidLogLevelSpec
```typescript
function isValidLogLevelSpec(spec: string) => boolean
```
Returns whether the given string is a valid log level spec in the `LOG_LEVEL` env var format.

### jsonParseWithSchema
```typescript
function jsonParseWithSchema<T>(json: string, schema: ZodFor<T>) => T
```
Parses a json string and then feeds it to a zod schema.

### jsonStringify
```typescript
function jsonStringify(obj: unknown, prettify?: boolean) => string
```
JSON.stringify helper that stringifies bigints, buffers, maps, and sets.

### makeBackoff
```typescript
function makeBackoff(retries: number[]) => Generator<number, void, unknown>
```
Generates a backoff sequence based on the array of retry intervals to use with the `retry` function.

### mapSchema
```typescript
function mapSchema<TKey, TValue>(key: ZodFor<TKey>, value: ZodFor<TValue>, maxSize: number) => ZodFor<Map<TKey, TValue>>
```
Creates a schema for a js Map type that matches the serialization used in jsonStringify.

### mapTuple
```typescript
function mapTuple<T extends any[], F extends (item: T[number]) => any>(tuple: T, fn: F) => MapTuple<T, F>
```
Annoyingly, mapping a tuple does not preserve length. This is a helper to preserve length during a map operation.

### mapValues
```typescript
function mapValues<K extends string | number | symbol, T, U>(obj: Record<K, T>, fn: (value: T, key: K) => U) => Record<K, U>
```
Returns a new object with the same keys and where each value has been passed through the mapping function.

### maxBy
```typescript
function maxBy<T>(arr: T[], fn: (x: T) => number | bigint) => T | undefined
```
Returns the element of the array that has the maximum value of the given function. In case of a tie, returns the first element with the maximum value.

### mean
```typescript
function mean(values: number[]) => number | undefined
```
Computes the mean of a numeric array. Returns undefined if the array is empty.

### median
```typescript
function median(arr: number[]) => number | undefined
```
Computes the median of a numeric array. Returns undefined if array is empty.

### merge
```typescript
function merge<T extends object, U extends object>(obj1: T, obj2: U | undefined) => T & { [key: string]: unknown }
```
Returns the result of merging two objects ignoring properties with undefined values.

### numToInt32BE
```typescript
function numToInt32BE(n: number, bufferSize: number) => Buffer<ArrayBuffer>
```
Serialize a number into a big-endian signed 32-bit integer Buffer with the specified buffer size. This function converts the input number into its binary representation and stores it in a Buffer with the provided buffer size. By default, the buffer size is set to 4 bytes which represents a 32-bit integer. The function will use the last 4 bytes of the buffer to store the serialized number. If the input number is outside the range of a 32-bit signed integer, the resulting serialization may be incorrect due to truncation.

### numToUInt16BE
```typescript
function numToUInt16BE(n: number, bufferSize: number) => Buffer<ArrayBuffer>
```

### numToUInt32BE
```typescript
function numToUInt32BE(n: number, bufferSize: number) => Buffer<ArrayBuffer>
```
Convert a number to a big-endian unsigned 32-bit integer Buffer. This function takes a number and an optional buffer size as input and creates a Buffer with the specified size (defaults to 4) containing the big-endian representation of the input number as an unsigned 32-bit integer. Note that the bufferSize should be greater than or equal to 4, otherwise the output Buffer might truncate the serialized value.

### numToUInt32LE
```typescript
function numToUInt32LE(n: number, bufferSize: number) => Buffer<ArrayBuffer>
```
Convert a number into a 4-byte little-endian unsigned integer buffer. The input number is serialized as an unsigned 32-bit integer in little-endian byte order, and returned as a Buffer of specified size (defaults to 4). If the provided bufferSize is greater than 4, the additional bytes will be padded with zeros.

### numToUInt8
```typescript
function numToUInt8(n: number) => Buffer<ArrayBuffer>
```
Convert a number to an 8-bit unsigned integer and return it as a Buffer of length 1. The input number is written as an 8-bit unsigned integer into the buffer. This function is useful for converting small numeric values to a standardized binary format that can be easily stored or transmitted.

### numberConfigHelper
```typescript
function numberConfigHelper(defaultVal: number, validationFn?: (val: number) => void) => Pick<ConfigMapping<number>, "parseEnv" | "defaultValue">
```
Generates parseEnv and default values for an integer config value. The default is used only when the environment variable is unset or empty. A set-but-invalid value (non-numeric, fractional, or outside the safe-integer range) throws rather than silently falling back to the default.

### omit
```typescript
function omit<T extends object, K extends string | number | symbol>(object: T, ...props: K[]) => Omit<T, K>
```
Returns a new object by omitting the given keys.

### omitConfigMappings
```typescript
function omitConfigMappings<T, K extends string | number | symbol>(configMappings: ConfigMappingsType<T>, keysToFilter: K[]) => ConfigMappingsType<Omit<T, K>>
```
Filters out a service's config mappings to exclude certain keys.

### optional
```typescript
function optional<T extends ZodTypeAny>(schema: T) => ZodPipe<ZodOptional<ZodNullable<T>>, ZodTransform<Awaited<NonNullable<output<T>>> | undefined, output<T> | null | undefined>>
```
Declares a parameter as optional. Use this over z.optional in order to accept nulls as undefineds. This is required as JSON does not have an undefined type, and null is used to represent it, so we need to convert nulls to undefineds as we parse. A wrapped `.default(...)` must fire when the field arrives as null, so normalize null and undefined to undefined before the schema runs. A default schema is fed the value directly; wrapping it in `.optional()` would short-circuit undefined past the default. A schema without a default is made optional so a missing value is accepted.

### optionalNumberConfigHelper
```typescript
function optionalNumberConfigHelper() => Pick<ConfigMapping<number>, "parseEnv">
```
Generates parseEnv for an optional numerical config value. Empty strings are already handled by getValueFromEnvWithFallback.

### overwriteLoggingStream
```typescript
function overwriteLoggingStream(stream: Writable) => void
```
Overwrites the logging stream with a different destination. Used by jest/setup.mjs to set up a pretty logger.

### padArrayEnd
```typescript
function padArrayEnd<T, N extends number>(arr: T[], elem: T, length: N, errorMsg: string) => Tuple<T, N>
```
Pads an array to the target length by appending an element to its end. Throws if target length exceeds the input array length. Does not modify the input array.

### padArrayStart
```typescript
function padArrayStart<T, N extends number>(arr: T[], elem: T, length: N) => Tuple<T, N>
```
Pads an array to the target length by prepending elements at the beginning. Throws if target length exceeds the input array length. Does not modify the input array.

### parse
```typescript
function parse<T extends [] | []>(args: IArguments, ...schemas: T) => []
```
Parses the given arguments using a tuple from the provided schemas.

### parseBooleanEnv
```typescript
function parseBooleanEnv(val: string | undefined) => boolean
```
Parses an env var as boolean. Returns true only if value is 1, true, or TRUE.

### parseLogLevelEnvVar
```typescript
function parseLogLevelEnvVar(logLevelEnvVar: string | undefined, defaultLevel: "silent" | "fatal" | "error" | "warn" | "info" | "verbose" | "debug" | "trace") => []
```
Parses the LOG_LEVEL env string into a default level and per-module filter overrides. Format: `<default_level>;<level>:<module1>,<module2>;<level>:<module3>;...` - First segment (before the first `;`) is the default log level for all modules. - Remaining segments are `level:module` pairs: apply the given level to the listed modules (comma-separated). - Later filters override earlier ones for overlapping module matches. - The `aztec:` prefix is stripped from module names; spaces are trimmed.

### parseWithOptionals
```typescript
function parseWithOptionals<T extends ZodTuple<any, any>>(args: any[], schema: T) => Promise<output<T>>
```
Parses the given arguments against a tuple, allowing empty for optional items.

### partition
```typescript
function partition<T>(items: T[], predicate: (item: T) => boolean) => []
```
Partitions the given iterable into two arrays based on the predicate.

### partitionAsync
```typescript
function partitionAsync<T>(items: T[], predicate: (item: T) => Promise<boolean>) => Promise<[]>
```
Partitions the given iterable into two arrays based on the predicate.

### percentageConfigHelper
```typescript
function percentageConfigHelper(defaultVal: number) => Pick<ConfigMapping<number>, "parseEnv" | "defaultValue">
```
Generates parseEnv and default values for a 0-1 percentage config value. The default is used only when the environment variable is unset or empty. A set-but-invalid value (not a finite number, or outside the 0-1 range) throws rather than silently falling back to the default.

### pick
```typescript
function pick<T extends object, U extends string | number | symbol>(object: T, ...props: U[]) => Pick<T, U>
```
Returns a new object by picking the given keys.

### pickConfigMappings
```typescript
function pickConfigMappings<T, K extends string | number | symbol>(configMappings: ConfigMappingsType<T>, keys: K[]) => ConfigMappingsType<Pick<T, K>>
```
Picks specific keys from the given configuration mappings.

### pickFromSchema
```typescript
function pickFromSchema<T extends object, S extends ZodObject<Readonly<{}>, $strip>>(obj: T, schema: S) => Partial<T>
```
Given an already parsed and validated object, extracts the keys defined in the given schema. Does not validate again.

### prefixBufferWithLength
```typescript
function prefixBufferWithLength(buf: Buffer) => Buffer<ArrayBuffer>
```
Adds a 4-byte byte-length prefix to a buffer.

### randomBigInt
```typescript
function randomBigInt(max: bigint) => bigint
```
Generate a random bigint less than max.

### randomBoolean
```typescript
function randomBoolean() => boolean
```
Generate a random boolean value.

### randomBytes
```typescript
function randomBytes(len: number) => Buffer<ArrayBufferLike>
```

### randomInt
```typescript
function randomInt(max: number) => number
```
Generate a random integer less than max.

### registerLoggingStream
```typescript
function registerLoggingStream(stream: Writable) => void
```
Registers an additional destination to the pino logger. Use only when working with destinations, not worker transports.

### removeArrayPaddingEnd
```typescript
function removeArrayPaddingEnd<T>(arr: T[], isEmpty: (item: T) => boolean) => T[]
```
Removes the right-padding for an array. Does not modify original array.

### removeLogBindingsHandler
```typescript
function removeLogBindingsHandler(handler: LogBindingsHandler) => void
```

### removeLogDataHandler
```typescript
function removeLogDataHandler(handler: LogDataHandler) => void
```

### resetActorColors
```typescript
function resetActorColors() => void
```
Resets the actor-to-color mapping. Useful for testing.

### resolveLogger
```typescript
function resolveLogger(module: string, loggerOrBindings?: Logger | LoggerBindings) => Logger
```
Returns a logger for the given module. If loggerOrBindings is already a Logger, returns it directly. Otherwise, creates a new logger with the given module name and bindings.

### resolver
```typescript
function resolver(_: any, value: any) => any
```

### retry
```typescript
function retry<Result>(fn: () => Promise<Result>, name: string, backoff: Generator<number, void, unknown>, log: Logger, failSilently: boolean) => Promise<Result>
```
Retry a given asynchronous function with a specific backoff strategy, until it succeeds or backoff generator ends. It logs the error and retry interval in case an error is caught. The function can be named for better log output. Use this instead of a hand-written `while (true) { try { ... } catch { await sleep(...) } }` loop. It retries on a thrown error; to wait for a condition to become true instead, use retryUntil. The default backoff never ends, so the call only settles once `fn` succeeds or throws NoRetryError. Pass `makeBackoff([...])` for a bounded number of attempts, after which the last error is rethrown.

### retryFastUntil
```typescript
function retryFastUntil<T>(fn: () => T | Promise<T | undefined> | undefined, name: string, timeout: number, interval: number) => Promise<NonNullable<Awaited<T>>>
```
Convenience wrapper around retryUntil with fast polling for tests. Uses 10s timeout and 100ms polling interval by default.

### retryTimes
```typescript
function retryTimes<T>(fn: () => T | Promise<T | undefined> | undefined, name: string, maxRetries: number, retryInterval: number) => Promise<NonNullable<Awaited<T>>>
```
Retry an asynchronous function until it returns a truthy value or the maximum number of retries is exceeded. The function is retried periodically with a fixed interval between attempts. Same truthiness and error semantics as retryUntil, but bounded by attempts rather than time.

### retryUntil
```typescript
function retryUntil<T>(fn: () => T | Promise<T | undefined> | undefined, name: string, timeout: RetryUntilTimeout, interval: number) => Promise<NonNullable<Awaited<T>>>
```
Retry an asynchronous function until it returns a truthy value or the specified timeout is exceeded. The function is retried periodically with a fixed interval between attempts. The operation can be named for better error messages. Will never timeout if the value is 0. Use this instead of a hand-written polling loop with `sleep`. Polling stops only on a truthy result, so a function whose success value can be `0`, `false` or `''` must wrap it (e.g. return `{ value }`). Errors thrown by `fn` are not retried: they reject the call immediately. To retry on errors, use retry.

### reviver
```typescript
function reviver(key: string, value: any) => any
```

### schemaHasMethod
```typescript
function schemaHasMethod<T extends ApiSchema>(schema: T, methodName: string) => boolean
```
Return whether an API schema defines a valid function schema for a given method name.

### secretFqConfigHelper
```typescript
function secretFqConfigHelper() => { defaultValue: undefined; parseEnv: (val: string) => SecretValue<Fq>; parseVal: (val: string) => SecretValue<Fq> }
```

### secretFrConfigHelper
```typescript
function secretFrConfigHelper() => { defaultValue: undefined; parseEnv: (val: string) => SecretValue<Fr>; parseVal: (val: string) => SecretValue<Fr> }
```

### secretStringConfigHelper
```typescript
function secretStringConfigHelper() => { defaultValue: undefined; parseEnv: (val: string) => SecretValue<string>; parseVal: (val: string) => SecretValue<string> }
```

### secretValueConfigHelper
```typescript
function secretValueConfigHelper<T>(parse: (val: string | undefined) => T) => Pick<ConfigMapping<SecretValue<T>>, "parseEnv" | "defaultValue"> & { parseVal: (val: string) => SecretValue<T> }
```

### serializeArrayOfBufferableToVector
```typescript
function serializeArrayOfBufferableToVector(objs: Bufferable[], prefixLength: number) => Buffer
```
For serializing an array of fixed length buffers.

### serializeArrayToSink
```typescript
function serializeArrayToSink(sink: BufferSink, objs: Sinkable[], prefixLength: number) => void
```
Streaming counterpart to `serializeArrayOfBufferableToVector`: write a length prefix (1 or 4 bytes) giving the number of serialized elements, then each element. Byte-identical to the buffer version.

### serializeBigInt
```typescript
function serializeBigInt(n: bigint, width: number) => Buffer<ArrayBufferLike>
```
Serialize a BigInt value into a Buffer of specified width. The function converts the input BigInt into its big-endian representation and stores it in a Buffer of the given width. If the width is not provided, a default value of 32 bytes will be used. It is important to provide an appropriate width to avoid truncation or incorrect serialization of large BigInt values.

### serializeDate
```typescript
function serializeDate(date: Date) => Buffer<ArrayBufferLike>
```
Serializes a Date object into a Buffer containing its timestamp as a big integer value. The resulting Buffer has a fixed width of 8 bytes, representing a 64-bit big-endian integer. This function is useful for converting date values into a binary format that can be stored or transmitted easily.

### serializeSignedBigInt
```typescript
function serializeSignedBigInt(n: bigint, width: number) => Buffer<ArrayBufferLike>
```
Serialize a signed BigInt value into a Buffer of specified width using two's complement.

### serializeToBuffer
```typescript
function serializeToBuffer(...objs: Bufferable[]) => Buffer
```
Serializes a list of objects contiguously.

### serializeToBufferArray
```typescript
function serializeToBufferArray(...objs: Bufferable[]) => Buffer<ArrayBufferLike>[]
```
Serializes a list of objects contiguously.

### serializeToFields
```typescript
function serializeToFields(...objs: Fieldable[]) => Fr[]
```
Serializes a list of objects contiguously.

### serializeToSink
```typescript
function serializeToSink(sink: BufferSink, ...objs: Sinkable[]) => void
```
Streaming counterpart to `serializeToBufferArray`: walk a list of Sinkables and append each to the sink. Dispatch matches `serializeToBufferArray` byte-for-byte. An object is serialized via `obj.toBuffer(sink)`; a migrated node writes into the sink and returns `undefined`, while a not-yet-migrated node ignores the argument and returns its `Buffer`, which we copy in. That return-value fallback is what makes the migration incremental. Dispatch is hot-pathed for the common case of objects exposing `toBuffer` (Fr/Fq and every other migrated leaf), and arrays recurse via an inner-array helper to avoid the per-call rest-args allocation that a spread-recurse would force on large flat arrays like the 1632-element ChonkProof field list.

### setLogLevel
```typescript
function setLogLevel(spec: string) => void
```
Updates the log level and per-module filters of all loggers created via createLogger, and of loggers created afterwards. Accepts the same format as the `LOG_LEVEL` env var (e.g. `info` or `debug;trace:sequencer,p2p`). Only affects the current thread: worker threads and spawned processes such as prover agents keep their own configuration.

### setSchema
```typescript
function setSchema<T>(value: ZodFor<T>, maxSize: number) => ZodFor<Set<T>>
```
Creates a schema for a js Set type that matches the serialization used in jsonStringify.

### sleep
```typescript
function sleep<T>(ms: number, returnValue?: T) => Promise<T>
```
Puts the current execution context to sleep for a specified duration. This simulates a blocking sleep operation by using an asynchronous function and a Promise that resolves after the given duration. Use this instead of `new Promise(resolve => setTimeout(resolve, ms))`. It cannot be cut short: when a `stop()` must interrupt the wait, use an InterruptibleSleep instance instead, or `RunningPromise` for a periodic loop.

### sleepUntil
```typescript
function sleepUntil<T>(target: Date, now: Date, returnValue?: T) => Promise<T>
```
Sleeps until the target date

### stdDev
```typescript
function stdDev(values: number[]) => number | undefined
```
Computes the standard deviation of a numeric array. Returns undefined if there are less than 2 points.

### sum
```typescript
function sum(arr: number[]) => number
```
Computes the sum of a numeric array.

### times
```typescript
function times<T>(n: number, fn: (i: number) => T) => T[]
```
Executes the given function n times and returns the results in an array.

### timesAsync
```typescript
function timesAsync<T>(n: number, fn: (i: number) => Promise<T>) => Promise<T[]>
```
Executes the given async function n times and returns the results in an array. Awaits each execution before starting the next one.

### timesParallel
```typescript
function timesParallel<T>(n: number, fn: (i: number) => Promise<T>) => Promise<T[]>
```
Executes the given async function n times in parallel and returns the results in an array.

### to2Fields
```typescript
function to2Fields(buf: Buffer) => []
```
Stores full 256 bits of information in 2 fields.

### toBigInt
```typescript
function toBigInt(buf: Buffer) => bigint
```
Parse a buffer as a big integer.

### toFriendlyJSON
```typescript
function toFriendlyJSON(obj: object) => string
```
Returns a user-friendly JSON representation of an object, showing buffers as hex strings.

### toHumanReadable
```typescript
function toHumanReadable(buf: Buffer, maxLen?: number) => string
```

### trimmedBytesLength
```typescript
function trimmedBytesLength(buf: Uint8Array) => number
```
Returns the number of bytes in the buffer, excluding any trailing zero bytes.

### truncateAndPad
```typescript
function truncateAndPad(buf: Buffer) => Buffer
```
Truncates SHA hashes to match Noir's truncated version

### tryJsonStringify
```typescript
function tryJsonStringify(obj: any, prettify?: boolean) => string | undefined
```
Calls jsonStringify but swallows errors. Use for logging, when you don't want to potentially introduce another thing that throws.

### uint8ArrayToNum
```typescript
function uint8ArrayToNum(array: Uint8Array) => number
```
Cast a uint8 array to a number.

### unfreeze
```typescript
function unfreeze<T>(obj: T) => Writeable<T>
```
Removes readonly modifiers for an object.

### unique
```typescript
function unique<T>(arr: T[]) => T[]
```
Removes duplicates from the given array.

### uniqueBy
```typescript
function uniqueBy<T, K extends string | number | bigint>(arr: T[], keyFn: (item: T) => K) => T[]
```
Removes duplicates from the given array using a key function. The first occurrence of each key is kept.

### variance
```typescript
function variance(values: number[]) => number | undefined
```
Computes the variance of a numeric array. Returns undefined if there are less than 2 points.

### withMaxDepth
```typescript
function withMaxDepth<T extends ZodTypeAny>(schema: T, maxDepth: number) => ZodPipe<ZodCustom<unknown, unknown>, T>
```
Wraps a recursive schema so that input nested more than `maxDepth` arrays or objects deep fails before zod recurses into it. Parsing deeply nested input through `z.lazy` otherwise overflows the stack.

### withTimeout
```typescript
function withTimeout<T>(promise: Promise<T>, timeoutMs: number, errorMessage?: string, opts: { unref?: boolean }) => Promise<T>
```
Waits for the given promise, rejecting with a TimeoutError if it does not settle within the given timeout. The timer is cleared as soon as either happens, so it never outlives the wait.

### zodFor
```typescript
function zodFor<T>() => <S extends ZodType<any, any, $ZodTypeInternals<any, any>>>(schema: unknown) => S
```
Creates a schema validator that enforces all properties of type T are present in the schema. This provides compile-time safety to ensure schemas don't miss optional properties.

## Types

### ApiSchemaFor
```typescript
type ApiSchemaFor = { [key: string]: unknown }
```
Maps all functions in an interface to their schema representation.

### Bufferable
```typescript
type Bufferable = boolean | Buffer | Uint8Array | number | bigint | string | { toBuffer: () => Buffer } | Bufferable[]
```
A type that can be written to a buffer.

### ConfigMappingsType
```typescript
type ConfigMappingsType = { [key: string]: unknown }
```

### DefineIfFlag
```typescript
type DefineIfFlag = unknown
```
Returns a type T based on a flag: T if true, undefined if false, optional otherwise.

### EnvVar
```typescript
type EnvVar = "REGISTRY_CONTRACT_ADDRESS" | "FEE_ASSET_HANDLER_CONTRACT_ADDRESS" | "NOIR_EXECUTE_BINARY_PATH" | "NOIR_EXECUTE_WORKING_DIRECTORY" | "API_KEY" | "API_PREFIX" | "ARCHIVER_POLLING_INTERVAL_MS" | "ARCHIVER_SKIP_HISTORICAL_LOGS_CHECK" | "ARCHIVER_URL" | "ARCHIVER_VIEM_POLLING_INTERVAL_MS" | "ARCHIVER_BATCH_SIZE" | "ARCHIVER_ORPHAN_PRUNE_NO_PROPOSAL_TOLERANCE" | "ARCHIVER_SKIP_ORPHAN_PROPOSED_BLOCK_PRUNING" | "AZTEC_ADMIN_PORT" | "AZTEC_NODE_DEBUG" | "AZTEC_ADMIN_API_KEY_HASH" | "AZTEC_DISABLE_ADMIN_API_KEY" | "AZTEC_RESET_ADMIN_API_KEY" | "AZTEC_NODE_ADMIN_URL" | "AZTEC_NODE_URL" | "AZTEC_PORT" | "BB_BINARY_PATH" | "BB_BOOSTED_BINARY_PATH" | "BB_USE_BOOSTED" | "BB_SKIP_CLEANUP" | "BB_WORKING_DIRECTORY" | "BB_NUM_IVC_VERIFIERS" | "BB_IVC_CONCURRENCY" | "BB_CHONK_VERIFY_MAX_BATCH" | "BB_CHONK_VERIFY_BATCH_CONCURRENCY" | "BB_DEBUG_OUTPUT_DIR" | "BOOTSTRAP_NODES" | "BLOB_ARCHIVE_API_URL" | "BLOB_FILE_STORE_URLS" | "BLOB_FILE_STORE_UPLOAD_URL" | "BLOB_HEALTHCHECK_UPLOAD_INTERVAL_MINUTES" | "BOT_DA_GAS_LIMIT" | "BOT_FEE_PAYMENT_METHOD" | "BOT_MIN_FEE_PADDING" | "BOT_FLUSH_SETUP_TRANSACTIONS" | "BOT_FOLLOW_CHAIN" | "BOT_L2_GAS_LIMIT" | "BOT_MAX_PENDING_TXS" | "BOT_NO_START" | "BOT_L1_MNEMONIC" | "BOT_L1_PRIVATE_KEY" | "BOT_L1_TO_L2_TIMEOUT_SECONDS" | "BOT_PRIVATE_KEY" | "BOT_ACCOUNT_SALT" | "BOT_PRIVATE_TRANSFERS_PER_TX" | "BOT_PUBLIC_TRANSFERS_PER_TX" | "BOT_RECIPIENT_ENCRYPTION_SECRET" | "BOT_TOKEN_CONTRACT" | "BOT_TOKEN_SALT" | "BOT_TX_INTERVAL_SECONDS" | "BOT_TX_MINED_WAIT_SECONDS" | "BOT_MAX_CONSECUTIVE_ERRORS" | "BOT_STOP_WHEN_UNHEALTHY" | "BOT_MODE" | "BOT_L2_TO_L1_MESSAGES_PER_TX" | "BOT_L1_TO_L2_SEED_COUNT" | "BOT_L1_TO_L2_SEED_INTERVAL" | "BOT_INBOX_MESSAGES_PER_BATCH" | "BOT_INBOX_CONSUME_MODE" | "BOT_INBOX_SATURATION_INTERVAL_SECONDS" | "COINBASE" | "CRS_PATH" | "DATA_DIRECTORY" | "DATA_STORE_MAP_SIZE_KB" | "DATA_STORE_MAX_READERS" | "ARCHIVER_STORE_MAP_SIZE_KB" | "BLOB_SINK_MAP_SIZE_KB" | "P2P_STORE_MAP_SIZE_KB" | "PROVER_BROKER_STORE_MAP_SIZE_KB" | "SIGNING_PROTECTION_MAP_SIZE_KB" | "WS_DB_MAP_SIZE_KB" | "ARCHIVE_TREE_MAP_SIZE_KB" | "NULLIFIER_TREE_MAP_SIZE_KB" | "NOTE_HASH_TREE_MAP_SIZE_KB" | "MESSAGE_TREE_MAP_SIZE_KB" | "PUBLIC_DATA_TREE_MAP_SIZE_KB" | "DEBUG" | "DEBUG_P2P_DISABLE_COLOCATION_PENALTY" | "ENABLE_PROVER_NODE" | "USE_AUTOMINE_SEQUENCER" | "AUTOMINE_ENABLE_PROVE_EPOCH" | "ETHEREUM_HOSTS" | "ETHEREUM_DEBUG_HOSTS" | "ETHEREUM_ALLOW_NO_DEBUG_HOSTS" | "FEE_RECIPIENT" | "FORCE_COLOR" | "GOVERNANCE_PROPOSER_FORCE_PAYLOAD_VOTE" | "GOVERNANCE_PROPOSER_PAYLOAD_ADDRESS" | "KEY_STORE_DIRECTORY" | "L1_CHAIN_ID" | "L1_CONSENSUS_HOST_URLS" | "ETHEREUM_HTTP_TIMEOUT_MS" | "ETHEREUM_HOSTS_GRADER_INTERVAL_MS" | "ETHEREUM_HOSTS_GRADER_PROBE_TIMEOUT_MS" | "ETHEREUM_HOSTS_GRADER_MAX_BLOCKS_BEHIND" | "ETHEREUM_HOSTS_GRADER_THRESHOLD" | "ETHEREUM_HOSTS_GRADER_WINDOW" | "ETHEREUM_HOSTS_GRADER_KEEP_DEMOTED" | "L1_CONSENSUS_HOST_API_KEYS" | "L1_CONSENSUS_HOST_API_KEY_HEADERS" | "L1_TX_FAILED_STORE" | "LOG_JSON" | "LOG_MULTILINE" | "LOG_NO_COLOR_PER_ACTOR" | "LOG_LEVEL" | "MNEMONIC" | "NETWORK" | "NETWORK_CONFIG_LOCATION" | "ALLOW_OVERRIDING_NETWORK_CONFIG" | "USE_AWS_LOGGING" | "USE_GCLOUD_LOGGING" | "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT" | "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT" | "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT" | "OTEL_COLLECT_INTERVAL_MS" | "OTEL_BSP_MAX_QUEUE_SIZE" | "OTEL_BSP_MAX_EXPORT_BATCH_SIZE" | "OTEL_BSP_SCHEDULE_DELAY" | "OTEL_EXCLUDE_METRICS" | "OTEL_INCLUDE_METRICS" | "OTEL_MIN_TRACE_DURATION_MS" | "OTEL_EXPORT_TIMEOUT_MS" | "PUBLIC_OTEL_EXPORTER_OTLP_METRICS_ENDPOINT" | "PUBLIC_OTEL_INCLUDE_METRICS" | "PUBLIC_OTEL_COLLECT_FROM" | "PUBLIC_OTEL_OPT_OUT" | "P2P_BATCH_TX_REQUESTER_SMART_PARALLEL_WORKER_COUNT" | "P2P_BATCH_TX_REQUESTER_DUMB_PARALLEL_WORKER_COUNT" | "P2P_BATCH_TX_REQUESTER_TX_BATCH_SIZE" | "P2P_BATCH_TX_REQUESTER_BAD_PEER_THRESHOLD" | "P2P_BLOCK_CHECK_INTERVAL_MS" | "P2P_BLOCK_REQUEST_BATCH_SIZE" | "P2P_BOOTSTRAP_NODE_ENR_VERSION_CHECK" | "P2P_BOOTSTRAP_NODES_AS_FULL_PEERS" | "P2P_ENABLED" | "P2P_DISCOVERY_DISABLED" | "P2P_GOSSIPSUB_D" | "P2P_GOSSIPSUB_DHI" | "P2P_GOSSIPSUB_DLO" | "P2P_GOSSIPSUB_DLAZY" | "P2P_GOSSIPSUB_FLOOD_PUBLISH" | "P2P_GOSSIPSUB_INTERVAL_MS" | "P2P_GOSSIPSUB_MCACHE_GOSSIP" | "P2P_GOSSIPSUB_MCACHE_LENGTH" | "P2P_GOSSIPSUB_SEEN_TTL" | "P2P_GOSSIPSUB_TX_INVALID_MESSAGE_DELIVERIES_DECAY" | "P2P_GOSSIPSUB_TX_INVALID_MESSAGE_DELIVERIES_WEIGHT" | "P2P_GOSSIPSUB_TX_TOPIC_WEIGHT" | "P2P_HEALTH_MIN_PEERS" | "P2P_L2_QUEUE_SIZE" | "P2P_MAX_GOSSIP_CLOCK_DISPARITY_MS" | "P2P_MAX_PEERS" | "P2P_PEER_BAN_DURATION_SECONDS" | "P2P_PEER_CHECK_INTERVAL_MS" | "P2P_PEER_FAILED_BAN_TIME_MS" | "P2P_PEER_PENALTY_VALUES" | "P2P_QUERY_FOR_IP" | "P2P_PUBLIC_IP_SERVICES" | "P2P_REQRESP_INDIVIDUAL_REQUEST_TIMEOUT_MS" | "P2P_REQRESP_DIAL_TIMEOUT_MS" | "P2P_REQRESP_OVERALL_REQUEST_TIMEOUT_MS" | "P2P_DISABLE_STATUS_HANDSHAKE" | "P2P_ALLOW_ONLY_VALIDATORS" | "P2P_MAX_AUTH_FAILED_ATTEMPTS_ALLOWED" | "P2P_REQRESP_OPTIMISTIC_NEGOTIATION" | "P2P_DOUBLE_SPEND_SEVERE_PEER_PENALTY_WINDOW" | "P2P_LISTEN_ADDR" | "P2P_PORT" | "P2P_BROADCAST_PORT" | "P2P_IP" | "P2P_ARCHIVED_TX_LIMIT" | "P2P_TRUSTED_PEERS" | "P2P_PRIVATE_PEERS" | "P2P_PREFERRED_PEERS" | "P2P_MAX_PENDING_TX_COUNT" | "P2P_SEEN_MSG_CACHE_SIZE" | "P2P_DROP_TX_CHANCE" | "P2P_TX_POOL_DELETE_TXS_AFTER_REORG" | "P2P_MIN_TX_POOL_AGE_MS" | "P2P_MISSING_TX_COLLECTION_DEADLINE_SLOTS" | "P2P_RPC_PRICE_BUMP_PERCENTAGE" | "P2P_KEEP_FINALIZED_TXS_FOR_SLOTS" | "P2P_TX_VALIDATION_CACHE_SIZE" | "DEBUG_P2P_INSTRUMENT_MESSAGES" | "PEER_ID_PRIVATE_KEY" | "PEER_ID_PRIVATE_KEY_PATH" | "PROVER_AGENT_COUNT" | "PROVER_AGENT_PROOF_TYPES" | "PROVER_AGENT_POLL_INTERVAL_MS" | "PROVER_BROKER_HOST" | "PROVER_BROKER_JOB_TIMEOUT_MS" | "PROVER_BROKER_POLL_INTERVAL_MS" | "PROVER_BROKER_JOB_MAX_RETRIES" | "PROVER_BROKER_BATCH_INTERVAL_MS" | "PROVER_BROKER_BATCH_SIZE" | "PROVER_BROKER_MAX_EPOCHS_TO_KEEP_RESULTS_FOR" | "PROVER_BROKER_DEBUG_REPLAY_ENABLED" | "PROVER_CANCEL_JOBS_ON_STOP" | "PROVER_ENQUEUE_CONCURRENCY" | "PROVER_COORDINATION_NODE_URLS" | "PROVER_PROOF_STORE" | "PROVER_FAILED_PROOF_STORE" | "PROVER_NODE_FAILED_EPOCH_STORE" | "PROVER_NODE_DISABLE_FULL_EPOCH_PROVING" | "PROVER_NODE_EARLY_BLOCK_PROVING" | "PROVER_NODE_DISABLE_PROOF_PUBLISH" | "PROVER_NODE_PROOF_SUBMISSION_TARGET_ADDRESS" | "PROVER_ID" | "PROVER_NODE_POLLING_INTERVAL_MS" | "PROVER_NODE_MAX_PENDING_JOBS" | "PROVER_NODE_MAX_PARALLEL_BLOCKS_PER_EPOCH" | "PROVER_NODE_TX_GATHERING_INTERVAL_MS" | "PROVER_NODE_TX_GATHERING_BATCH_SIZE" | "PROVER_NODE_TX_GATHERING_MAX_PARALLEL_REQUESTS_PER_NODE" | "PROVER_NODE_TX_GATHERING_TIMEOUT_MS" | "PROVER_PUBLISHER_PRIVATE_KEY" | "PROVER_PUBLISHER_PRIVATE_KEYS" | "PROVER_PUBLISHER_ADDRESSES" | "PROVER_PUBLISHER_ALLOW_INVALID_STATES" | "PROVER_REAL_PROOFS" | "PROVER_TEST_DELAY_FACTOR" | "PROVER_TEST_DELAY_MS" | "PROVER_TEST_DELAY_TYPE" | "PROVER_TEST_VERIFICATION_DELAY_MS" | "PXE_AUTO_SYNC" | "PXE_CONCURRENT_CONTRACT_SYNC_ENABLED" | "PXE_L2_BLOCK_BATCH_SIZE" | "PXE_PROVER_ENABLED" | "PXE_SYNC_CHAIN_TIP" | "RPC_MAX_BATCH_SIZE" | "RPC_MAX_BODY_SIZE" | "RPC_HTTP_HEADERS_TIMEOUT_MS" | "RPC_HTTP_KEEP_ALIVE_TIMEOUT_MS" | "RPC_CORS_ALLOW_ANY_ORIGIN" | "RPC_TRUST_CLIENT_ID_HEADER" | "RPC_CORS_ALLOWED_HEADERS" | "RPC_CORS_ALLOWED_ORIGINS" | "RPC_SIMULATE_PUBLIC_MAX_GAS_LIMIT" | "RPC_SIMULATE_PUBLIC_MAX_DEBUG_LOG_MEMORY_READS" | "RPC_UNSEEN_BLOCK_BY_NUMBER_WAIT_MS" | "RPC_UNSEEN_BLOCK_BY_HASH_WAIT_MS" | "OFFENSE_COLLECTION_ENABLED" | "SENTINEL_ENABLED" | "SENTINEL_HISTORY_LENGTH_IN_EPOCHS" | "SENTINEL_HISTORIC_EPOCH_PERFORMANCE_LENGTH_IN_EPOCHS" | "SENTINEL_EPOCH_END_BUFFER_SLOTS" | "SEQ_MAX_TX_PER_BLOCK" | "SEQ_MAX_TX_PER_CHECKPOINT" | "SEQ_MIN_TX_PER_BLOCK" | "SEQ_PUBLISH_TXS_WITH_PROPOSALS" | "SEQ_MAX_DA_BLOCK_GAS" | "SEQ_MAX_L2_BLOCK_GAS" | "SEQ_PER_BLOCK_ALLOCATION_MULTIPLIER" | "SEQ_PER_BLOCK_DA_ALLOCATION_MULTIPLIER" | "SEQ_REDISTRIBUTE_CHECKPOINT_BUDGET" | "SEQ_PUBLISHER_PRIVATE_KEY" | "SEQ_PUBLISHER_PRIVATE_KEYS" | "SEQ_PUBLISHER_ADDRESSES" | "SEQ_PUBLISHER_ALLOW_INVALID_STATES" | "SEQ_PUBLISHER_FORWARDER_ADDRESS" | "SEQ_PUBLISHER_PREVIOUS_L1_BLOCK_WAIT_TIMEOUT_MS" | "SEQ_PUBLISHER_PREVIOUS_L1_BLOCK_WAIT_POLL_INTERVAL_MS" | "PUBLISHER_FUNDING_THRESHOLD" | "PUBLISHER_FUNDING_AMOUNT" | "PUBLISHER_LOW_BALANCE_WARNING_MULTIPLIER" | "SEQ_POLLING_INTERVAL_MS" | "SEQ_L1_PUBLISHING_TIME_ALLOWANCE_IN_SLOT" | "SEQ_ATTESTATION_PROPAGATION_TIME" | "SEQ_CHECKPOINT_PROPOSAL_PREPARE_TIME" | "CHECKPOINT_PROPOSAL_SYNC_GRACE_SECONDS" | "SEQ_MIN_BLOCK_DURATION" | "SEQ_BLOCK_DURATION_MS" | "SEQ_LAST_BLOCK_DURATION_MS" | "SEQ_EXPECTED_BLOCK_PROPOSALS_PER_SLOT" | "SEQ_BUILD_CHECKPOINT_IF_EMPTY" | "SEQ_SECONDS_BEFORE_INVALIDATING_BLOCK_AS_COMMITTEE_MEMBER" | "SEQ_SECONDS_BEFORE_INVALIDATING_BLOCK_AS_NON_COMMITTEE_MEMBER" | "SEQ_SKIP_CHECKPOINT_PUBLISH_PERCENT" | "SEQ_MIN_PEERS_TO_PROPOSE" | "SEQ_SKIP_BUILDING_ABOVE_L1_FEE_CAPS" | "SLASH_VALIDATORS_ALWAYS" | "SLASH_VALIDATORS_NEVER" | "SLASH_DATA_WITHHOLDING_PENALTY" | "SLASH_DATA_WITHHOLDING_TOLERANCE_SLOTS" | "SLASH_INACTIVITY_PENALTY" | "SLASH_INACTIVITY_TARGET_PERCENTAGE" | "SLASH_INACTIVITY_CONSECUTIVE_EPOCH_THRESHOLD" | "SLASH_INVALID_BLOCK_PENALTY" | "SLASH_INVALID_CHECKPOINT_PROPOSAL_PENALTY" | "SLASH_DUPLICATE_PROPOSAL_PENALTY" | "SLASH_DUPLICATE_ATTESTATION_PENALTY" | "SLASH_OVERRIDE_PAYLOAD" | "SLASH_PROPOSE_INVALID_ATTESTATIONS_PENALTY" | "SLASH_PROPOSE_DESCENDANT_OF_CHECKPOINT_WITH_INVALID_ATTESTATIONS_PENALTY" | "SLASH_ATTEST_INVALID_CHECKPOINT_PROPOSAL_PENALTY" | "SLASH_UNKNOWN_PENALTY" | "SLASH_GRACE_PERIOD_L2_SLOTS" | "SLASH_OFFENSE_EXPIRATION_ROUNDS" | "SLASH_MAX_PAYLOAD_SIZE" | "SLASH_EXECUTE_ROUNDS_LOOK_BACK" | "SYNC_MODE" | "SYNC_SNAPSHOTS_URLS" | "SYNC_SNAPSHOTS_URL" | "TELEMETRY" | "TEST_ACCOUNTS" | "TEST_PRELOAD_STANDARD_CONTRACTS" | "SPONSORED_FPC" | "PREFUND_ADDRESSES" | "TX_COLLECTION_FAST_NODES_TIMEOUT_BEFORE_REQ_RESP_MS" | "TX_COLLECTION_FAST_NODE_INTERVAL_MS" | "TX_COLLECTION_FAST_MAX_PARALLEL_REQUESTS_PER_NODE" | "TX_COLLECTION_NODE_RPC_MAX_BATCH_SIZE" | "TX_COLLECTION_NODE_RPC_URLS" | "TX_COLLECTION_MISSING_TXS_COLLECTOR_TYPE" | "TX_COLLECTION_FILE_STORE_URLS" | "TX_COLLECTION_FILE_STORE_FAST_DELAY_MS" | "TX_COLLECTION_FILE_STORE_FAST_WORKER_COUNT" | "TX_COLLECTION_FILE_STORE_FAST_BACKOFF_BASE_MS" | "TX_COLLECTION_FILE_STORE_FAST_BACKOFF_MAX_MS" | "TX_FILE_STORE_URL" | "TX_FILE_STORE_UPLOAD_CONCURRENCY" | "TX_FILE_STORE_MAX_QUEUE_SIZE" | "TX_FILE_STORE_ENABLED" | "TX_PUBLIC_SETUP_ALLOWLIST" | "TXE_PORT" | "TRANSACTIONS_DISABLED" | "VALIDATOR_ATTESTATIONS_POLLING_INTERVAL_MS" | "VALIDATOR_DISABLED" | "VALIDATOR_MAX_DA_BLOCK_GAS" | "VALIDATOR_MAX_L2_BLOCK_GAS" | "VALIDATOR_MAX_TX_PER_BLOCK" | "VALIDATOR_MAX_TX_PER_CHECKPOINT" | "VALIDATOR_PRIVATE_KEYS" | "VALIDATOR_PRIVATE_KEY" | "VALIDATOR_ADDRESSES" | "ROLLUP_VERSION" | "WS_BLOCK_CHECK_INTERVAL_MS" | "WS_BLOCK_REQUEST_BATCH_SIZE" | "L1_READER_VIEM_POLLING_INTERVAL_MS" | "WS_DATA_DIRECTORY" | "WS_HISTORY_RETENTION" | "WS_NUM_HISTORIC_CHECKPOINTS" | "WS_NUM_HISTORIC_BLOCKS" | "ETHEREUM_SLOT_DURATION" | "AZTEC_SLOT_DURATION" | "AZTEC_EPOCH_DURATION" | "AZTEC_TARGET_COMMITTEE_SIZE" | "AZTEC_LAG_IN_EPOCHS_FOR_VALIDATOR_SET" | "AZTEC_LAG_IN_EPOCHS_FOR_RANDAO" | "AZTEC_PROOF_SUBMISSION_EPOCHS" | "AZTEC_ACTIVATION_THRESHOLD" | "AZTEC_EJECTION_THRESHOLD" | "AZTEC_LOCAL_EJECTION_THRESHOLD" | "AZTEC_MANA_TARGET" | "AZTEC_PROVING_COST_PER_MANA" | "AZTEC_INITIAL_ETH_PER_FEE_ASSET" | "AZTEC_SLASHING_QUORUM" | "AZTEC_SLASHING_ROUND_SIZE_IN_EPOCHS" | "AZTEC_SLASHING_LIFETIME_IN_ROUNDS" | "AZTEC_SLASHING_EXECUTION_DELAY_IN_ROUNDS" | "AZTEC_SLASHING_VETOER" | "AZTEC_SLASHING_OFFSET_IN_ROUNDS" | "AZTEC_SLASHING_DISABLE_DURATION" | "AZTEC_SLASH_AMOUNT_SMALL" | "AZTEC_SLASH_AMOUNT_MEDIUM" | "AZTEC_SLASH_AMOUNT_LARGE" | "AZTEC_SLASHER_ENABLED" | "AZTEC_GOVERNANCE_PROPOSER_QUORUM" | "AZTEC_GOVERNANCE_PROPOSER_ROUND_SIZE" | "AZTEC_GOVERNANCE_VOTING_DURATION" | "AZTEC_EXIT_DELAY_SECONDS" | "AZTEC_ENTRY_QUEUE_BOOTSTRAP_VALIDATOR_SET_SIZE" | "AZTEC_ENTRY_QUEUE_BOOTSTRAP_FLUSH_SIZE" | "AZTEC_ENTRY_QUEUE_FLUSH_SIZE_MIN" | "AZTEC_ENTRY_QUEUE_FLUSH_SIZE_QUOTIENT" | "AZTEC_ENTRY_QUEUE_MAX_FLUSH_SIZE" | "L1_GAS_LIMIT_BUFFER_PERCENTAGE" | "L1_GAS_PRICE_MAX" | "L1_FEE_PER_GAS_GWEI_MAX" | "L1_BLOB_FEE_PER_GAS_MAX" | "L1_BLOB_FEE_PER_GAS_GWEI_MAX" | "L1_PRIORITY_FEE_BUMP_PERCENTAGE" | "L1_PRIORITY_FEE_RETRY_BUMP_PERCENTAGE" | "L1_MINIMUM_PRIORITY_FEE_PER_GAS_GWEI" | "L1_MINIMUM_PRIORITY_FEE_PER_GAS_FOR_CAP_GWEI" | "L1_FIXED_PRIORITY_FEE_PER_GAS" | "L1_FIXED_PRIORITY_FEE_PER_GAS_GWEI" | "L1_TX_MONITOR_MAX_ATTEMPTS" | "L1_TX_MONITOR_CHECK_INTERVAL_MS" | "L1_TX_MONITOR_STALL_TIME_MS" | "L1_TX_MONITOR_TX_TIMEOUT_MS" | "L1_TX_MONITOR_CANCEL_TX_ON_TIMEOUT" | "L1_TX_MONITOR_TX_CANCELLATION_TIMEOUT_MS" | "L1_TX_MONITOR_TX_UNSEEN_CONSIDERED_DROPPED_MS" | "FAUCET_MNEMONIC_ADDRESS_INDEX" | "FAUCET_ETH_AMOUNT" | "FAUCET_INTERVAL_MS" | "FAUCET_L1_ASSETS" | "K8S_POD_NAME" | "K8S_POD_UID" | "K8S_NAMESPACE_NAME" | "ENABLE_AUTO_SHUTDOWN" | "WEB3_SIGNER_URL" | "SKIP_ARCHIVER_INITIAL_SYNC" | "BLOB_ALLOW_EMPTY_SOURCES" | "BLOB_PREFER_FILESTORES" | "BLOB_FILE_STORE_TIMEOUT_MS" | "FISHERMAN_MODE" | "MAX_ALLOWED_ETH_CLIENT_DRIFT_SECONDS" | "MAX_BLOCKS_PER_CHECKPOINT" | "LEGACY_BLS_CLI" | "DEBUG_FORCE_TX_PROOF_VERIFICATION" | "VALIDATOR_ALLOW_EPHEMERAL_SIGNING_PROTECTION" | "VALIDATOR_HA_SIGNING_ENABLED" | "VALIDATOR_HA_NODE_ID" | "VALIDATOR_HA_POLLING_INTERVAL_MS" | "VALIDATOR_HA_SIGNING_TIMEOUT_MS" | "VALIDATOR_SIGNER_CALL_TIMEOUT_MS" | "VALIDATOR_HA_MAX_STUCK_DUTIES_AGE_MS" | "VALIDATOR_HA_OLD_DUTIES_MAX_AGE_H" | "VALIDATOR_HA_DATABASE_URL" | "VALIDATOR_HA_RUN_MIGRATIONS" | "VALIDATOR_HA_POOL_MAX" | "VALIDATOR_HA_POOL_MIN" | "VALIDATOR_HA_POOL_IDLE_TIMEOUT_MS" | "VALIDATOR_HA_POOL_CONNECTION_TIMEOUT_MS"
```

### EpochNumber
```typescript
type EpochNumber = Branded<number, "EpochNumber">
```
Creates an EpochNumber from a number.

### Fieldable
```typescript
type Fieldable = Fr | boolean | number | bigint | Buffer | { toFr: () => Fr } | { toField: () => Fr } | { toFields: () => Fr[] } | Fieldable[]
```
A type that can be converted to a Field or a Field array.

### FieldsOf
```typescript
type FieldsOf = { [key: string]: unknown }
```
Strips methods of a type.

### FunctionsOf
```typescript
type FunctionsOf = { [key: string]: unknown }
```
Extracts methods of a type.

### LogData
```typescript
type LogData = Record<string, string | number | bigint | boolean | {} | undefined | null>
```
Structured log data to include with the message.

### LogFilters
```typescript
type LogFilters = [][]
```

### LogFn
```typescript
type LogFn = (msg: string, data?: unknown) => void
```
A callable logger instance.

### LogLevel
```typescript
type LogLevel = typeof LogLevels[number]
```

### LogLevels
```typescript
type LogLevels = readonly []
```

### Logger
```typescript
type Logger = { [key: string]: unknown } & { error: ErrorLogFn; fatal: ErrorLogFn } & { createChild: (childModule: string) => Logger; getBindings: () => LoggerBindings; ... }
```
Logger that supports multiple severity levels.

### LoggerBindings
```typescript
type LoggerBindings = unknown
```
Optional bindings to pass to createLogger for additional context.

### NetworkConfig
```typescript
type NetworkConfig = z.infer<typeof NetworkConfigSchema>
```

### NetworkConfigMap
```typescript
type NetworkConfigMap = z.infer<typeof NetworkConfigMapSchema>
```

### NetworkNames
```typescript
type NetworkNames = "local" | "staging" | "testnet" | "mainnet" | "next-net" | "devnet" | string
```

### PartialBy
```typescript
type PartialBy = Omit<T, K> & Partial<Pick<T, K>>
```
Marks a set of properties of a type as optional.

### PickDefined
```typescript
type PickDefined = Prettify<Pick<T, { [key: string]: unknown }[keyof T]>>
```
Picks only the defined (non-undefined) properties of a type.

### PickIfFlag
```typescript
type PickIfFlag = unknown
```
Returns a type with fields conditionally required based on a flag

### Prettify
```typescript
type Prettify = { [key: string]: unknown } & {}
```
Resolves a record-like type. Lifted from viem.

### RetryUntilTimeout
```typescript
type RetryUntilTimeout = number | { timeout: number } | { dateProvider?: DateProvider; deadline: Date }
```
Timeout specification accepted by retryUntil. Either a plain number of seconds, an explicit `{ timeout }` in seconds, or an absolute `{ deadline }` with an optional DateProvider used to read the current time. A deadline is converted to the remaining seconds at call time; a deadline that has already passed yields a zero remaining budget, matching the immediate-timeout semantics of a non-positive numeric timeout.

### Serializable
```typescript
type Serializable = Bufferable & Fieldable
```

### Sinkable
```typescript
type Sinkable = boolean | Buffer | Uint8Array | number | bigint | string | {} | Sinkable[]
```
A value that can be appended to a BufferSink. Mirrors `Bufferable`, but the object arm allows the optional-sink overload of `toBuffer` so a legacy `toBuffer(): Buffer` and a migrated `toBuffer(sink?)` both fit.

### SlotNumber
```typescript
type SlotNumber = Branded<number, "SlotNumber">
```
Creates a SlotNumber from a number.

### Tuple
```typescript
type Tuple = unknown
```
Represents a fixed-length array.

### Writeable
```typescript
type Writeable = { [key: string]: unknown }
```
Removes readonly modifiers for a type.

### ZERO
```typescript
type ZERO = SlotNumber
```
The zero slot value.

### levels
```typescript
type levels = { labels: any; values: { verbose: number } }
```

### logFilters
```typescript
type logFilters = LogFilters
```

### logLevel
```typescript
type logLevel = "silent" | "fatal" | "error" | "warn" | "info" | "verbose" | "debug" | "trace"
```

### logger
```typescript
type logger = Logger<"verbose", boolean>
```

### pinoPrettyOpts
```typescript
type pinoPrettyOpts = { colorize: boolean; customColors: string; ... }
```
Pino-pretty options for direct use (e.g., jest/setup.mjs). Includes function-based messageFormat for per-actor coloring when enabled.

### schemas
```typescript
type schemas = { BigInt: ZodPipe<ZodUnion<readonly []>, ZodCoercedBigInt<string | number | bigint>>; Boolean: ZodUnion<readonly []>; ... }
```

### sizeCheckedBeforeParse
```typescript
type sizeCheckedBeforeParse = WeakSet<$ZodType<unknown, unknown, $ZodTypeInternals<unknown, unknown>>>
```
Pipes whose input guard checks the size of the record they feed before it parses any entry, which zod's own checks cannot show. This is the opt-out of the unbounded-container walker, the only reader: it treats a record that is the immediate output of one of these pipes as bounded. Only `boundedRecord` adds to it.
