//! Records, generated ordering and rendering, `Map`/`Set`, and open user exceptions (`ADR-025`, `ADR-026`).

use crate::support::{as_int, run_full_err, run_full_ok, run_str};
use obfusku_runtime::Value;

#[test]
fn record_field_access_and_update() {
    let v = run_full_ok(
        "Point ≔ { x: ⟁ ⟢ y: ⟁ }\np ≔ Point { x: 1 ⟢ y: 2 }\nq ≔ p.{ x: 10 }\n\
         result ≔ q.x ✚ q.y ✚ p.x\n❧",
    );
    assert_eq!(as_int(v), 13);
}

#[test]
fn nested_record_access_chains() {
    let v = run_full_ok(
        "P ≔ { x: ⟁ }\nS ≔ { a: P ⟢ b: P }\ns ≔ S { a: P { x: 1 } ⟢ b: P { x: 5 } }\n\
         result ≔ s.b.x ☠︎ s.a.x\n❧",
    );
    assert_eq!(as_int(v), 4);
}

#[test]
fn unknown_record_field_is_a_type_error() {
    let ds = run_full_err("P ≔ { x: ⟁ }\np ≔ P { x: 1 }\nresult ≔ p.z\n❧");
    assert!(ds[0].message.contains("no field") || ds[0].message.contains("field named"));
}

#[test]
fn update_with_the_wrong_field_type_is_a_type_error() {
    let ds = run_full_err("P ≔ { x: ⟁ }\np ≔ P { x: 1 }\nresult ≔ p.{ x: \"s\" }\n❧");
    assert!(ds[0].message.contains("field 'x'"), "{:?}", ds[0]);
}

#[test]
fn ordering_covers_strings_adts_and_nested_values() {
    assert!(matches!(
        run_full_ok("result ≔ \"apple\" < \"banana\"\n❧"),
        Value::Bool(true)
    ));
    assert!(matches!(
        run_full_ok("S ≔ { A(⟁) ⟢ B }\nresult ≔ A(9) < B\n❧"),
        Value::Bool(true)
    ));
    assert!(matches!(
        run_full_ok("S ≔ { A(⟁) ⟢ B }\nresult ≔ A(1) < A(2)\n❧"),
        Value::Bool(true)
    ));
    // IEEE-754 still governs a bare Real.
    assert!(matches!(
        run_full_ok("n ≔ 0.0 ÷ 0.0\nresult ≔ n < 1.0\n❧"),
        Value::Bool(false)
    ));
}

#[test]
fn ordering_a_function_is_a_type_error_even_through_a_generic() {
    let ds = run_full_err(
        "λmax2(a: t, b: t): t → ⟡ (a > b) { ◉ → a ⟢ ◎ → b }\nλf(n: ⟁): ⟁ → n\n\
         result ≔ max2(f, f)\n❧",
    );
    assert!(ds[0].message.contains("ordering"), "{:?}", ds[0]);
}

#[test]
fn generic_function_with_an_ordering_constraint_works_at_many_types() {
    let v = run_full_ok(
        "λmax2(a: t, b: t): t → ⟡ (a > b) { ◉ → a ⟢ ◎ → b }\n\
         s ≔ max2(\"a\", \"b\")\nresult ≔ max2(3, 2)\n❧",
    );
    assert_eq!(as_int(v), 3);
}

#[test]
fn show_renders_records_variants_and_lists_in_source_form() {
    assert_eq!(
        run_str("P ≔ { x: ⟁ ⟢ y: ⟁ }\nresult ≔ ⍕(⁝(P { x: 1 ⟢ y: 2 }, ⊘))\n❧"),
        "⁝(P { x: 1 ⟢ y: 2 }, ⊘)"
    );
    assert_eq!(run_str("S ≔ { C(⧆) }\nresult ≔ ⍕(C(1.5))\n❧"), "C(1.5)");
    assert_eq!(run_str("result ≔ ⍕(\"a\\\"b\")\n❧"), "\"a\\\"b\"");
}

#[test]
fn rendering_a_function_is_a_type_error() {
    let ds = run_full_err("λf(n: ⟁): ⟁ → n\nresult ≔ ⍕(f)\n❧");
    assert!(ds[0].message.contains("rendering"), "{:?}", ds[0]);
}

#[test]
fn array_construction_and_combination() {
    assert_eq!(
        run_str("result ≔ ⍕(⊕(⌷(1)(3)(⍪(⍳(3))(⊠(2)(9))))(100))\n❧"),
        "[1, 2, 9, 100]"
    );
    assert_eq!(run_str("result ≔ ⍕(⍋([3, 1, 2]))\n❧"), "[1, 2, 3]");
}

#[test]
fn large_array_is_built_and_folded_without_quadratic_copying() {
    let v = run_full_ok(
        "big ≔ ⊡(λ(x: ⟁) → x)(⍳(200000))\n\
         result ≔ ⊞(λ(a: ⟁) → λ(x: ⟁) → a ✚ x)(0)(big)\n❧",
    );
    assert_eq!(as_int(v), 19_999_900_000);
}

#[test]
fn map_and_set_are_persistent_and_ordered() {
    assert_eq!(
        run_str(
            "m ≔ ⊎(⊎(⍬)(\"b\")(2))(\"a\")(1)\nm2 ≔ ⊖(m)(\"a\")\n\
             result ≔ ⍕(⁝(⍕(m), ⁝(⍕(m2), ⊘)))\n❧"
        ),
        "⁝(\"⍬[\\\"a\\\" ↦ 1, \\\"b\\\" ↦ 2]\", ⁝(\"⍬[\\\"b\\\" ↦ 2]\", ⊘))"
    );
    let v = run_full_ok("s ≔ ⊌(⊌(⍭)(3))(3)\nresult ≔ ⊚(s)\n❧");
    assert_eq!(as_int(v), 1);
}

#[test]
fn map_lookup_returns_an_optional() {
    let v = run_full_ok("m ≔ ⊎(⍬)(1)(\"one\")\nresult ≔ ⟡ ⌕(m)(1) { ⧫(s) → ⍴(s) ⟢ ⦰ → 0 }\n❧");
    assert_eq!(as_int(v), 3);
}

#[test]
fn map_keys_must_be_orderable() {
    let ds = run_full_err("λf(n: ⟁): ⟁ → n\nresult ≔ ⊎(⍬)(f)(1)\n❧");
    assert!(ds[0].message.contains("ordering"), "{:?}", ds[0]);
}

#[test]
fn user_declared_exception_is_raised_and_caught_by_variant() {
    let v = run_full_ok(
        "☈ NotFound(⌘)\n☈ Bad(⟁, ⌘)\nλfind(k: ⌘): ⟁ → ☄ NotFound(k)\n\
         result ≔ ☊ find(\"x\") λ(e) → ⟡ e { NotFound(k) → 1 ⟢ Bad(n, m) → n ⟢ _ → 0 }\n❧",
    );
    assert_eq!(as_int(v), 1);
}

#[test]
fn exception_match_without_a_wildcard_is_rejected_as_open() {
    let ds = run_full_err("☈ NotFound(⌘)\nresult ≔ ☊ 1 λ(e) → ⟡ e { NotFound(k) → 1 }\n❧");
    assert!(ds[0].message.contains("open type"), "{:?}", ds[0]);
}

#[test]
fn uncaught_user_exception_is_reported_with_its_rendering() {
    let ds = run_full_err("☈ NotFound(⌘)\nλf(n: ⟁): ⟁ → ☄ NotFound(\"k\")\nresult ≔ f(1)\n❧");
    assert!(ds[0].message.contains("NotFound(\"k\")"), "{:?}", ds[0]);
}

#[test]
fn a_second_program_on_one_thread_sees_its_own_record_layout() {
    // The runtime keeps declared-type metadata per thread; a later
    // program redeclaring the same record name must replace it, not
    // inherit the first program's field order.
    let a = run_full_ok("A ≔ { x: ⟁ ⟢ y: ⟁ }\nresult ≔ (A { x: 1 ⟢ y: 2 }).y\n❧");
    let b = run_full_ok("A ≔ { y: ⟁ ⟢ x: ⟁ }\nresult ≔ (A { y: 1 ⟢ x: 2 }).y\n❧");
    assert_eq!(as_int(a), 2);
    assert_eq!(as_int(b), 1);
}

#[test]
fn the_first_key_of_a_map_is_its_smallest() {
    let v = run_full_ok("m ≔ ⊎(⊎(⍬)(7)(\"b\"))(3)(\"a\")\nresult ≔ ⟡ ⍇(m) { ⧫(k) → k ⟢ ⦰ → 0 }\n❧");
    assert_eq!(as_int(v), 3);
}

#[test]
fn a_partially_applied_native_is_reusable() {
    let v = run_full_ok("put ≔ ⊙([1, 2])(0)\nresult ≔ put(30)[0] ✚ put(5)[0] ✚ put(7)[1]\n❧");
    assert_eq!(as_int(v), 37);
}

#[test]
fn a_hash_map_lists_in_insertion_order_and_older_versions_stay() {
    let out = run_str(
        "a ≔ ⧈⊎(⧈⊎(⧈)(7)(\"b\"))(3)(\"a\")\n\
         b ≔ ⧈⊖(⧈⊎(a)(9)(\"c\"))(7)\n\
         result ≔ ⍕(a) ✚ \" \" ✚ ⍕(b) ✚ \" \" ✚ ⍕(⧈⊛(a)) ✚ ⍕(⧈⌸(b)) ✚ ⍕(⧈⌹(b))\n❧",
    );
    assert_eq!(
        out,
        "⧈[7 ↦ \"b\", 3 ↦ \"a\"] ⧈[3 ↦ \"a\", 9 ↦ \"c\"] \
         2⁝(3, ⁝(9, ⊘))⁝(\"a\", ⁝(\"c\", ⊘))"
    );
}

#[test]
fn hash_maps_are_typed_compared_and_built_in_a_loop() {
    let v = run_full_ok(
        "λfill(m: ⧈ ▷ ⟁ ▷ ⟁, i: ⟁): ⧈ ▷ ⟁ ▷ ⟁ → ⟡ (i ≡ 100) {\n\
           ◉ → m\n\
           ⟢ ◎ → fill(⧈⊎(m)(i)(i ✱ 2), i ✚ 1)\n\
         }\n\
         a ≔ fill(⧈, 0)\n\
         same ≔ ⧈⊎(⧈⊖(a)(5))(5)(10) ≡ a\n\
         result ≔ ⟡ ⧈⌕(a)(40) { ⧫(n) → ⟡ same { ◉ → n ⟢ ◎ → 0 } ⟢ ⦰ → 0 }\n❧",
    );
    assert_eq!(as_int(v), 80);
}

#[test]
fn a_hash_map_crosses_threads() {
    let v = run_full_ok(
        "m ≔ ⧈⊎(⧈)(1)(41)\n\
         result ≔ ⇶(λ(k) → ⟡ ⧈⌕(m)(k) { ⧫(n) → n ✚ 1 ⟢ ⦰ → 0 })([1, 1])[1]\n❧",
    );
    assert_eq!(as_int(v), 42);
}

#[test]
fn parameters_passed_on_unchanged_reach_self_and_other_tail_calls() {
    let v = run_full_ok(
        "λlast(a: ⟁, b: [⟁], n: ⟁): ⟁ → a ✱ 100 ✚ b[0] ✚ n\n\
         λloop(a: ⟁, b: [⟁], n: ⟁): ⟁ → ⟡ (n ≡ 3) {\n\
           ◉ → last(a, b, n)\n\
           ⟢ ◎ → loop(a, b, n ✚ 1)\n\
         }\n\
         result ≔ loop(7, [20], 0)\n❧",
    );
    assert_eq!(as_int(v), 723);
}

#[test]
fn tuples_are_built_matched_nested_and_compared() {
    let v = run_full_ok(
        "λswap(p: (⟁, ⟁)): (⟁, ⟁) → ⟡ p { (a, b) → (b, a) }\n\
         n ≔ ⟡ (swap((1, 2)), 3) { ((x, y), z) → x ✱ 100 ✚ y ✱ 10 ✚ z }\n\
         result ≔ ⟡ (2, 1) < (2, 3) { ◉ → n ⟢ ◎ → 0 }\n❧",
    );
    assert_eq!(as_int(v), 213);
}

#[test]
fn a_bracket_that_opens_a_line_does_not_continue_the_line_above() {
    let v = run_full_ok(
        "λpick(a: ⟁): [⟁] → (\n\
           b ≔ a\n\
           [b, b]\n\
         )\n\
         result ≔ pick(\n  4)[1]\n❧",
    );
    assert_eq!(as_int(v), 4);
}

#[test]
fn while_do_while_and_for_loops_nest_and_change_outer_cells() {
    let v = run_full_ok(
        "λrun(n: ⟁): ⟁ → (\n\
           total ≔˚ 0\n\
           i ≔˚ 0\n\
           ↻ i < n {\n\
             ∀ x ← ⍳(n) {\n\
               y ≔ x ✚ i\n\
               total ⚙︎ total ✚ y\n\
             }\n\
             i ⚙︎ i ✚ 1\n\
           }\n\
           ↻ { total ⚙︎ total ✚ 1000 } total < 0\n\
           total\n\
         )\n\
         result ≔ run(3)\n❧",
    );
    assert_eq!(as_int(v), 1018);
}

#[test]
fn a_long_loop_uses_no_stack() {
    let v = run_full_ok(
        "λcount(n: ⟁): ⟁ → (i ≔˚ 0 ↻ i < n { i ⚙︎ i ✚ 1 } i)\n\
         result ≔ count(1000000)\n❧",
    );
    assert_eq!(as_int(v), 1_000_000);
}

#[test]
fn a_variable_a_closure_or_call_can_see_stays_shared() {
    let v = run_full_ok(
        "λbump(c: ˚ ▷ ⟁): ∅ → c ⚙︎ c ✚ 100\n\
         λrun(n: ⟁): ⟁ → (\n\
           seen ≔˚ 0\n\
           passed ≔˚ 0\n\
           get ≔ λ(k: ⟁) → seen ✚ k\n\
           ∀ x ← ⍳(n) {\n\
             seen ⚙︎ seen ✚ x\n\
             bump(˚passed)\n\
           }\n\
           get(0) ✱ 1000 ✚ passed\n\
         )\n\
         result ≔ run(3)\n❧",
    );
    assert_eq!(as_int(v), 3300);
}

#[test]
fn a_variable_is_read_before_a_later_operand_rebinds_it() {
    let v = run_full_ok(
        "λrun(n: ⟁): ⟁ → (\n\
           a ≔˚ n\n\
           b ≔ a ✚ (u ≔ a ⚙︎ 10 a)\n\
           xs ≔˚ [0, 0, 0]\n\
           before ≔ xs\n\
           ∀ i ← ⍳(3) {\n\
             xs ⚙︎ ⊙(xs, i, i ✚ 1)\n\
           }\n\
           b ✱ 100 ✚ xs[2] ✱ 10 ✚ before[2]\n\
         )\n\
         result ≔ run(1)\n❧",
    );
    assert_eq!(as_int(v), 1130);
}

#[test]
fn a_loop_at_top_level_and_one_that_catches_inside() {
    let v = run_full_ok(
        "result ≔ (\n\
           total ≔˚ 0\n\
           ∀ d ← [1, 0, 2] {\n\
             total ⚙︎ total ✚ ☊ (10 ÷ d) λ(e) → 100\n\
           }\n\
           total\n\
         )\n❧",
    );
    assert_eq!(as_int(v), 115);
}

#[test]
fn a_program_may_name_something_hash_and_still_loop() {
    let v = run_full_ok("# ≔ 7\nresult ≔ (t ≔˚ 0 ∀ x ← [1, 2] { t ⚙︎ t ✚ x } t ✚ #)\n❧");
    assert_eq!(as_int(v), 10);
}

#[test]
fn an_array_that_fails_to_update_is_intact_for_the_handler_and_after_it() {
    let v = run_full_ok(
        "λrun(i: ⟁): ⟁ → (\n\
           xs ≔˚ [1, 2]\n\
           ys ≔ [3]\n\
           a ≔ ☊ (u ≔ xs ⚙︎ ⊙(xs, i, 9) 0) λ(e) → xs[0] ✚ ys[0]\n\
           b ≔ ☊ (zs ≔ ⊕(ys, 4) zs[i]) λ(e) → ys[0]\n\
           a ✱ 100 ✚ b ✱ 10 ✚ xs[1] ✚ #(ys)\n\
         )\n\
         result ≔ run(5)\n❧",
    );
    assert_eq!(as_int(v), 433);
}

#[test]
fn a_copied_function_keeps_its_own_names_and_argument_order() {
    let v = run_full_ok(
        "k ≔ 100\n\
         λadd(x: ⟁, y: ⟁): ⟁ → (z ≔ x ✚ k z ☠︎ y)\n\
         λtwice(x: ⟁): ⟁ → add(add(x, 1), x)\n\
         λrun(x: ⟁): ⟁ → (\n\
           k ≔ 7\n\
           y ≔ 3\n\
           v ≔˚ 10\n\
           a ≔ add(y, k)\n\
           b ≔ add(v, (u ≔ v ⚙︎ 20 v))\n\
           a ✱ 1000000 ✚ b ✱ 1000 ✚ twice(x)\n\
         )\n\
         result ≔ run(5)\n❧",
    );
    assert_eq!(as_int(v), 96_090_199);
}

#[test]
fn a_parallel_worker_runs_copied_functions() {
    let v = run_full_ok(
        "λdouble(x: ⟁): ⟁ → x ✱ 2\n\
         λboth(x: ⟁): ⟁ → double(x) ✚ double(x ✚ 1)\n\
         result ≔ ⇶(both, [1, 2])[1]\n❧",
    );
    assert_eq!(as_int(v), 10);
}

#[test]
fn functions_that_call_each_other_are_not_copied_without_end() {
    let v = run_full_ok(
        "λeven(n: ⟁): ○ → ⟡ (n ≡ 0) { ◉ → ◉ ⟢ ◎ → odd(n ☠︎ 1) }\n\
         λodd(n: ⟁): ○ → ⟡ (n ≡ 0) { ◉ → ◎ ⟢ ◎ → even(n ☠︎ 1) }\n\
         λask(n: ⟁): ○ → even(n)\n\
         result ≔ ask(10)\n❧",
    );
    assert!(matches!(v, obfusku_runtime::Value::Bool(true)));
}

#[test]
fn an_array_says_whether_it_holds_a_value() {
    let source = "a \u{2254} [(1, \"x\"), (2, \"y\")]\n\
                  result \u{2254} \u{2355}([\u{2377}(a, (2, \"y\")), \u{2377}(a, (2, \"x\")), \u{2377}([], 1)])\n\u{2767}";
    assert_eq!(run_str(source), "[\u{25c9}, \u{25ce}, \u{25ce}]");
}
