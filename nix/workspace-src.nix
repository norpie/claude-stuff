# The workspace cut down to the crates a package builds and tests with, so a change to any other crate
# leaves its hash alone. `crates` lists the package's own and every path dependency, dev ones included.
{ lib, crates }:
lib.fileset.toSource {
  root = ../.;
  fileset = lib.fileset.unions (
    [
      ../Cargo.toml
      ../Cargo.lock
    ]
    ++ map (c: ../crates + "/${c}") crates
  );
}
