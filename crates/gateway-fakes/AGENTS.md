# Rules for gateway-fakes

- Never depend on the `gateway` crate, not even as a dev or build dependency.
- A fake does only what the spec says the Gateway asks of the real service
  in the stage being built; anything more goes on `archive/LATER.md`.
- The Gateway must reach a fake only through settings a user could set
  (`[local] llama_server_path`, `RUNVIL_LLAMA_SERVER`, `[hf] base_url`,
  `RUNVIL_GITHUB_API_URL`); a fake never needs the Gateway to know it is a
  fake.
- The fakes listen on `127.0.0.1` only and write only inside the folder the
  test gave them.
- Every test uses its own `TestDir`, removes it at the end, and stops only
  the processes it started, by handle. Name tests plainly: never with an S-,
  C- or E- ID.
