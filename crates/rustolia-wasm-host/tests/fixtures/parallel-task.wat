;; SPDX-License-Identifier: GPL-3.0-only
(component
  (import "during-task" (func $during-task (param "handler" u64)))
  (core func $notify (canon lower (func $during-task)))
  (core module $guest
    (import "host" "during-task" (func $notify (param i64)))
    (global $calls (mut i64) (i64.const 0))
    (func (export "handle-task") (param $handler i64) (result i64)
      local.get $handler
      call $notify
      global.get $calls
      i64.const 1
      i64.add
      global.set $calls
      global.get $calls))
  (core instance $host (export "during-task" (func $notify)))
  (core instance $guest (instantiate $guest (with "host" (instance $host))))
  (func (export "handle-task") (param "handler" u64) (result u64)
    (canon lift (core func $guest "handle-task"))))
