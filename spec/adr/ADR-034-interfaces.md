# ADR-034: User-declared interfaces

## Status

Accepted.

## Context

Generated operations (`≡`, `<`, `⍕`) work on every data type, but a program
had no way to name an operation of its own that several types provide.

## Glyphs and syntax

`⌬` declares an interface; `⊨` ("models") implements it for one type.

```
⌬ Show(a) {
  show: a → ⌘ ⟢
  tagged: a → ⌘ → ⌘
}

⊨ Show(Point) {
  λshow(p: Point): ⌘ → "point " ✚ ⍕(p.x)
  λtagged(p: Point, tag: ⌘): ⌘ → tag ✚ show(p)
}

λboth(a: t, b: t): ⌘ → show(a) ✚ show(b)     // needs Show of t, inferred
```

```
InterfaceDeclaration      ::= "⌬" Tag "(" identifier ")" "{" Signature ("⟢" Signature)* "}"
Signature                 ::= identifier ":" Type
ImplementationDeclaration ::= "⊨" Tag "(" Target ")" "{" (FunctionDeclaration "⟢"?)+ "}"
Target                    ::= BaseType | Tag
```

## Semantics

- A method is an ordinary top-level name. Its signature starts with the
  interface's type variable, and the implementation is chosen by the type of
  that first argument.
- Using a method at a type with no implementation is a type error. A generic
  function that uses one carries the requirement in its type, as it does for
  `<`.
- An implementation provides exactly the interface's methods, each at the
  signature with the variable replaced by the target. A generic target
  (`List`) is implemented for every argument type, so its methods may not
  require anything of the arguments.
- There is at most one implementation of an interface for a type.
- Declarations are visible to what follows them, like any other.
  Implementations travel with imports, transitively. Method names are like any
  other export: using or implementing an interface needs the module that
  declares it imported.
- `Cell` and function types implement nothing.

## Consequences

- No dictionaries are passed: a method looks at its argument and tail-calls
  the implementation, so recursion through a method stays tail recursive.
- A method that only *returns* the interface type (`empty: a`) cannot be
  declared; there is no argument to choose by.
- There are no superinterfaces, default methods or explicit constraints in
  annotations.
