.pragma library

// The colours of the charts (Overview), and nowhere else. They were checked together on a card's surface
// (#343434) for contrast and for people who do not tell red from green: a new one is checked with the
// others. A mark wears them, never a text.

// zXMR, by what happened to it: the same colour wherever it is drawn.
var series = { minted: "#4A90E2", burned: "#DE6A45", circulating: "#1FA385" }

// The parts of a whole, in their order: one hue, light to dark.
var steps = ["#F2F2F2", "#C4C4C4", "#9A9A9A", "#757575"]

// `parts` (`{ tone, … }`), each with its `color`: `error` for one that went wrong, the next step for the others.
function colored(parts, error) {
    let step = 0
    return parts.map(p => Object.assign({ color: p.tone === "bad" ? error : steps[Math.min(step++, steps.length - 1)] }, p))
}
