# Protocol Circuits

- App circuits
- private-kernel
    - init
    - inner
    - reset
    - private only:
        - tail
        - hiding
    - public fns:
        - tail-to-public
        - hiding-to-public

## General circuit pattern

A circuit-specific `validator` validates the consistency of all private inputs to the circuit without mutating any of the input data.

A circuit-specific public inputs `composer` then generates the outputs (public inputs) of the circuit from the private inputs.

Sometimes, the `composer` will perform validation (which should really be the job of the `validator`), simply because it was too cumbersome to build the circuits the "proper" way. In such cases, there should be a comment highlighting and justifying that deviation from the norm.

Generation of the outputs is sometimes done through an unconstrained function for efficiency reasons. The composer then efficiently constrains the correctness of those generated outputs relative to the circuit's private inputs. Auditors should pay extra attention to ensure such unconstrained outputs are being constrained.

## Unravelling a circuit's private inputs and public inputs

Many of the input/output structs of a circuit are huge, spanning many many files. If your human brain wants to read them more easily, there's a couple of janky scripts at `noir-protocol-circuits/scripts/unravel_struct.js` and `noir-protocol-circuits/scripts/unravel_favourite_structs.sh`.
