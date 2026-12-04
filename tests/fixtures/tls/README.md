Test certificates for the HTTPS tests (`tests/https_test.rs`). They are made for these tests
only and are not secret: `ca.pem` is a throwaway test authority (its key was not kept), and
`a-*` / `b-*` are two certificates for `localhost` and `127.0.0.1` signed by it, valid for 100
years. Never use them for anything else.
