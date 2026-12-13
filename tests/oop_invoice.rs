//! examples/oop_invoice.ps (#1786): an invoice built from document classes
//! (lib/oop.ps over lib/pagekit.ps). The money is whole cents, so the checks
//! here are exact: the totals are worked out again below, in integers, from
//! the invoice's own figures, and compared with what the objects answer; the
//! printed rows must add up; and a letterhead swapped in (a subclass given
//! as one field) must move nothing below the header.
use pscat::Interp;

const PAGE_W: usize = 612;
const PAGE_H: usize = 792;
/// The letterhead's rules end at y 685 (page coordinates, origin bottom left),
/// so every pixel row from here down is the body of the invoice.
const BODY_FROM_ROW: usize = PAGE_H - 682;

/// The invoice classes and objects, loaded without the page.
fn loaded() -> Interp {
    let mut it = Interp::with_page(PAGE_W as u32, PAGE_H as u32).expect("test page");
    it.capture_stdout();
    it.run_str("/OopInvoiceLoadOnly true def (examples/oop_invoice.ps) run")
        .unwrap_or_else(|e| panic!("example: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands were left behind");
    it
}

/// Run `code`, which prints with `=`, and return what it printed.
fn say(it: &mut Interp, code: &str) -> String {
    let before = it.captured_stdout().len();
    it.run_str(code)
        .unwrap_or_else(|e| panic!("{code}: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "{code}: a dictionary was left open");
    assert!(
        it.operand_stack().is_empty(),
        "{code}: operands left behind"
    );
    let text = String::from_utf8_lossy(&it.captured_stdout()[before..]).to_string();
    text.trim_end().to_string()
}

fn cents(it: &mut Interp, selector: &str) -> i64 {
    say(it, &format!("/{selector} invoice send ="))
        .parse()
        .expect("integer cents")
}

/// The invoice's figures, taken from the example's data and worked out in
/// integer arithmetic: quantities in tenths, prices in cents.
struct Expected {
    lines: Vec<i64>,
    subtotal: i64,
    discount: i64,
    net: i64,
    tax: i64,
    total: i64,
    paid: i64,
    balance: i64,
}

fn expected() -> Expected {
    // (quantity in tenths, price in cents) for the five lines of the example.
    let lines: Vec<i64> = [(145, 8500), (1200, 385), (40, 6200), (30, 3850), (10, 2400)]
        .iter()
        .map(|&(tenths, price)| (tenths * price + 5) / 10)
        .collect();
    let subtotal: i64 = lines.iter().sum();
    let discount = -((subtotal * 10 + 50) / 100); // 10%, half a cent rounds up
    let net = subtotal + discount;
    let tax = (net * 825 + 5000) / 10_000; // 8.25%
    let total = net + tax;
    let paid = -50_000;
    Expected {
        lines,
        subtotal,
        discount,
        net,
        tax,
        total,
        paid,
        balance: total + paid,
    }
}

#[test]
fn the_totals_are_exact() {
    let mut it = loaded();
    let want = expected();
    // The same figures written out, so a change to the arithmetic above
    // cannot quietly agree with a change to the example.
    assert_eq!(want.lines, [123_250, 46_200, 24_800, 11_550, 2_400]);
    assert_eq!(
        (
            want.subtotal,
            want.discount,
            want.net,
            want.tax,
            want.total,
            want.balance
        ),
        (208_200, -20_820, 187_380, 15_459, 202_839, 152_839)
    );
    for (selector, value) in [
        ("subtotal", want.subtotal),
        ("discount", want.discount),
        ("net", want.net),
        ("tax", want.tax),
        ("total", want.total),
        ("paid", want.paid),
        ("balance", want.balance),
    ] {
        assert_eq!(cents(&mut it, selector), value, "/{selector}");
    }
}

#[test]
fn the_printed_rows_add_up() {
    let mut it = loaded();
    let want = expected();
    // Each line answers /amount, whatever its class (Hours is a Line).
    let lines = say(
        &mut it,
        "[ invoice /items get { /amount exch send } forall ] ==",
    );
    let lines: Vec<i64> = lines
        .trim_matches(|c| c == '[' || c == ']')
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(lines, want.lines);
    assert_eq!(lines.iter().sum::<i64>(), want.subtotal);
    // The totals block: subtotal, discount, tax, total, deposit, balance due.
    let rows = say(
        &mut it,
        "[ /summary invoice send { /amount exch send } forall ] ==",
    );
    let rows: Vec<i64> = rows
        .trim_matches(|c| c == '[' || c == ']')
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(rows.len(), 6, "{rows:?}");
    assert_eq!(
        rows[0] + rows[1] + rows[2],
        rows[3],
        "subtotal + discount + tax = total"
    );
    assert_eq!(rows[3] + rows[4], rows[5], "total + deposit = balance due");
    assert_eq!(rows[5], want.balance);
    // And the labels the rows print.
    assert_eq!(
        say(
            &mut it,
            "/summary invoice send { /label exch send = } forall"
        )
        .lines()
        .collect::<Vec<_>>(),
        [
            "Subtotal",
            "Returning-client discount 10%",
            "Sales tax, 8.25%",
            "Total",
            "Deposit received, 3 November",
            "Balance due"
        ]
    );
}

#[test]
fn each_kind_of_line_answers_for_itself() {
    let mut it = loaded();
    let hours = say(
        &mut it,
        "/it invoice /items get 0 get def /qtytext it send = /ratetext it send = /amount it send =",
    );
    assert_eq!(
        hours.lines().collect::<Vec<_>>(),
        ["14.5 h", "$85.00 / h", "123250"]
    );
    let line = say(
        &mut it,
        "/it invoice /items get 1 get def /qtytext it send = /ratetext it send = /amount it send =",
    );
    assert_eq!(line.lines().collect::<Vec<_>>(), ["120", "$3.85", "46200"]);
}

#[test]
fn money_is_written_the_way_it_is_printed() {
    let mut it = loaded();
    let out = say(
        &mut it,
        "[ 0 5 99 100 -20820 100000 123456789 -5 ] { usd = } forall",
    );
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "$0.00",
            "$0.05",
            "$0.99",
            "$1.00",
            "-$208.20",
            "$1,000.00",
            "$1,234,567.89",
            "-$0.05"
        ]
    );
}

#[test]
fn ties_round_up_on_a_discount_as_on_a_charge() {
    // Half a cent: 10% of 5 cents. The discount is rounded as a positive
    // number and then negated, so it is -1, not 0.
    let mut it = loaded();
    let out = say(
        &mut it,
        "/lone << /items [ << /price 5 >> /new Line send ] /payments [ ]
           /discounts [ << /percent 10 >> /new Discount send ] /taxrate 0 >> /with invoice send def
         /subtotal lone send = /discount lone send = /net lone send = /balance lone send =",
    );
    assert_eq!(out.lines().collect::<Vec<_>>(), ["5", "-1", "4", "4"]);
}

/// The page, painted from `invoice` or a copy of it.
fn paint(it: &mut Interp, who: &str) -> Vec<u8> {
    say(it, &format!("/paint {who} send"));
    it.gfx().pixmap.data().to_vec()
}

fn row(page: &[u8], y: usize) -> &[u8] {
    &page[y * PAGE_W * 4..(y + 1) * PAGE_W * 4]
}

#[test]
fn a_letterhead_swaps_in_without_other_changes() {
    let mut it = loaded();
    let branded = paint(&mut it, "invoice");
    // Ink in the header and in the body, so the identical-body check below
    // cannot pass on two blank bodies.
    let ink =
        |from: usize, to: usize| (from..to).any(|y| row(&branded, y).chunks(4).any(|p| p[0] < 100));
    assert!(ink(0, BODY_FROM_ROW), "the header is blank");
    assert!(ink(BODY_FROM_ROW, PAGE_H), "the body is blank");

    // A third letterhead, written here and not in the example: it overrides
    // one method. The invoice is not edited to accept it.
    say(
        &mut it,
        "/Bare Letterhead << >> classbegin /rules { } def classend def
         /bare << /who (Plain Co.) /contact [ (1 Nowhere Lane) ] >> /new Bare send def",
    );
    let totals = cents(&mut it, "total");
    for (head, name) in [
        ("plain", "the base Letterhead"),
        ("bare", "a subclass made by the test"),
    ] {
        say(
            &mut it,
            &format!("/swapped << /letterhead {head} >> /with invoice send def"),
        );
        let page = paint(&mut it, "swapped");
        assert_eq!(
            say(&mut it, "/total swapped send ="),
            totals.to_string(),
            "{name}: the total moved"
        );
        // The body, from just under the header's rules to the foot, is the same pixels.
        for y in BODY_FROM_ROW..PAGE_H {
            assert_eq!(
                row(&page, y),
                row(&branded, y),
                "{name}: pixel row {y} moved"
            );
        }
        // The header itself is different.
        let changed = (0..BODY_FROM_ROW).any(|y| row(&page, y) != row(&branded, y));
        assert!(changed, "{name}: the header did not change");
    }
    // The original invoice still has its letterhead: /with made a copy.
    assert_eq!(
        say(&mut it, "invoice /letterhead get /classname exch send ="),
        "PressHead"
    );
}

#[test]
fn an_added_line_changes_the_page_and_the_total() {
    // The negative control for the checks above: the totals and the pixels
    // follow the data, so they are not constants the test agrees with.
    let mut it = loaded();
    let before = paint(&mut it, "invoice");
    say(
        &mut it,
        "/dearer << /items [ invoice /items get aload pop
             << /what (Extra) /price 100 >> /new Line send ] >> /with invoice send def",
    );
    let page = paint(&mut it, "dearer");
    assert_ne!(page, before);
    assert_eq!(say(&mut it, "/subtotal dearer send ="), "208300");
    assert_eq!(say(&mut it, "/balance dearer send ="), "152936");
}

#[test]
fn the_example_runs_to_showpage_cleanly() {
    let mut it = Interp::with_page(PAGE_W as u32, PAGE_H as u32).expect("test page");
    it.capture_stdout();
    it.run_str("(examples/oop_invoice.ps) run")
        .unwrap_or_else(|e| panic!("example: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3);
    assert!(it.operand_stack().is_empty());
    assert!(
        it.captured_stdout().is_empty(),
        "the example printed something"
    );
}
