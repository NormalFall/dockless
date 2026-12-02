# Security Policy

Dockless is an embedded HTTP server and configuration portal intended for
`no_std` devices that are often deployed on local networks, captive portals, or
directly exposed to untrusted clients. Because these devices frequently control
physical hardware and store credentials, security must be considered at every
layer: firmware storage, network configuration, and application-level auth.

## Supported Versions

The project is in early development and APIs change between commits. Security
fixes are applied to the latest revision of the default branch. If you need a
stable deployment, pin a specific revision and track changes to this document.

## Security Model and Scope

Dockless provides:

- An async HTTP server with static files and API routing
- A configuration portal with generated forms
- Password login and HMAC-signed JWT token validation
- `NoAuth`, a no-op auth implementation for development

Dockless **does not** currently provide:

- TLS/HTTPS transport encryption
- Encrypted or authenticated firmware storage
- Protection against an attacker with physical access to the device
- Hardened password hashing (for example, salted KDFs such as
  PBKDF2/Argon2/scrypt) or constant-time credential comparison guarantees

These limitations are important. Read the next section before deploying.

## Known Security Limitations

### 1. SHA-256 password storage is only as strong as the flash protection

Passwords are stored as a SHA-256 digest rather than in plaintext. This is
**not** equivalent to secure password storage:

- The digest is unsalted, so identical passwords produce identical hashes and
  precomputed rainbow tables apply.
- SHA-256 is fast, so an attacker who extracts the digest can brute-force weak
  or common passwords quickly.
- **If the device flash is left unencrypted, the password digest can be read
  directly, and the password is breachable.**

Mitigations:

- Enable flash encryption and secure boot on the target where supported.
- Disable or lock debug interfaces (JTAG/UART bootloaders) in production.
- Use a long, high-entropy password so that offline guessing is impractical
  even if the digest is extracted.

### 2. Do not use password auth over an open AP for provisioning

A common pattern is to start an access point, serve a configuration page, and
ask the user for a password. This is currently **dangerous**:

- Dockless does not yet implement TLS, so HTTP traffic is sent in cleartext.
- On an open (unencrypted) Wi-Fi network, anyone nearby can capture the
  password, session token, and submitted configuration.
- An attacker can also impersonate the device or inject responses.

Recommended alternatives:

- **Use WPA2 (preferably WPA3) to protect the provisioning AP** instead of
  relying on a password field submitted over an open network.
- Keep the provisioning window short and disable the AP after setup.
- **Wait for the TLS implementation in Dockless** before sending credentials
  over an untrusted or open network.
- Never expose the configuration portal over the public internet without an
  encrypted transport in front of it.