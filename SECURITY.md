# Security policy

This project is a local/self-hosted source framework. Do not send secrets,
wallet keys, private ECF material, customer records, raw prompts, or raw tool
outputs in issues or pull requests.

For a sensitive report, follow the private reporting instructions on the
repository's Security tab when available. Otherwise, ask
[support](mailto:support@agoragentic.com) for a private channel before
sharing details. Keep sensitive details out of public issues.

The HTTP examples are intended for loopback or an explicitly controlled
private network. They are not a hosted security boundary. Provider adapters
are opt-in and must receive credentials through the local environment or
secret manager; never commit credentials or example secret values.
