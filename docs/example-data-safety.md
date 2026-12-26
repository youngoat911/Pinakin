# Example data safety

Examples, screenshots, and test fixtures should never contain real account details or private user data.

## Safe example data

- Use clearly fictional names, hosts, and identifiers.
- Replace tokens and passwords with placeholders that cannot be mistaken for real secrets.
- Remove local file paths, device names, and network addresses from logs.
- Check image metadata before adding screenshots to documentation.

## Reviewing a contribution

Search the change for email addresses, keys, and copied configuration. If a real secret appears, stop the review, remove it from history where required, and ask the owner to rotate it.

## Keeping examples useful

Safe data should still show the shape and size of real input, including edge cases such as long names and empty fields.
