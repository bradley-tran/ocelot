;; The program that the tests in `programs.rs` run. `program.wasm` is made from this with
;; `wat2wasm program.wat`.
(module
  (import "script" "base" (global $base i32))
  (import "script" "call" (func $call (param i32) (result i32)))
  (import "script" "take" (func $take (param externref) (result i32 i64)))
  (memory (export "memory") 256)
  (table $calls (export "calls") 3 funcref)
  (table $values (export "values") 10 externref)
  (global $last (export "last") (mut externref) (ref.null extern))
  (elem (table $calls) (i32.const 0) func $count)

  ;; Calls and values
  (func (export "add") (param i32) (result i32) (i32.add (global.get $base) (local.get 0)))
  (func (export "same") (param i64 f32 f64 externref) (result i64 f32 f64 externref)
    (local.get 0) (local.get 1) (local.get 2) (local.get 3))
  (func (export "ask") (param i32) (result i32) (i32.add (call $call (local.get 0)) (i32.const 1)))
  (func (export "give") (param externref) (result i32 i64) (call $take (local.get 0)))
  (func (export "keep") (param i32 externref)
    (table.set $values (local.get 0) (local.get 1))
    (global.set $last (local.get 1)))

  ;; Memory
  (func (export "read") (param i32) (result i32) (i32.load8_u (local.get 0)))
  (func (export "write") (param i32 i32) (i32.store8 (local.get 0) (local.get 1)))
  (func (export "grow") (param i32) (result i32) (memory.grow (local.get 0)))

  ;; Things that go wrong, and those that take long
  (func (export "fail") unreachable)
  (func (export "divide") (param i32 i32) (result i32) (i32.div_s (local.get 0) (local.get 1)))
  (func (export "start") (param i32) (call_indirect $calls (local.get 0)))
  (func $count (export "count") (param i32) (result i32)
    (if (result i32) (local.get 0)
      (then (i32.add (i32.const 1) (call $count (i32.sub (local.get 0) (i32.const 1)))))
      (else (i32.const 0))))
  (func (export "spin") (loop $again (br $again))))
