// A model's own input wired straight to its own output - the smallest
// alias set that reads two ways, and the witness a rollback switch
// spent forty-one days without.
//
// Section 9.1: a connector that is one value rather than a set of
// members is joined on itself, and one member of the set states what
// the others carry. Which one is a question of causality, and here both
// members are causal: `u` is an input of the model and `y` an output of
// it. Seen from inside, a value handed down from above is a source and
// the model's own output is where a value leaves, so `u` states the set
// and stands at its own declared start. Both names come out at 3.
//
// Read the other way round - the model's own output taken for a source
// - `u` is equated to `y` and nothing gives either of them a value.
// That is the refusal a generic adder wiring its `a[i]` straight on to
// its `s[i]` met, and it reads:
//
//   unbalanced model: 1 algebraic equation(s) for 2 unknown(s);
//   nothing determines y
//
// `OXIDELICA_TOP_OUTPUT_AS_SOURCE=1` brings that reading back, so one
// binary shows both sides. Without this model nothing in the tree did:
// the switch was born on 2026-10-21, no test named it, and every example
// answered the same with it set as without, so a road back that had
// stopped working would have looked exactly like one that worked.

package P
  connector In = input Real;
  connector Out = output Real;

  model Test
    In u(start = 3);
    Out y;
  equation
    connect(u, y);
  end Test;
end P;
