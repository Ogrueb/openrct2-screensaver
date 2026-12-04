#!/usr/bin/env python3
"""Lines of Python per top-level function and class, the rewrite pilot's size unit.

    python3 rewrite/tools/pysize.py tools/unzstd.py [more files] [--tsv]

A line counts when it holds code: blank lines, comment-only lines and docstrings (a function's,
class's or module's first statement when it is a string) do not count. A line shared by two
units counts for the first. Statements outside any top-level def or class (imports, constants,
tables) are one unit named "<module>". A class is one unit: its methods are not split out.
Prints `file<TAB>unit<TAB>lines` rows, or a JSON object with --json.
"""
import ast, io, json, sys, tokenize


def code_lines(source):
    """The line numbers that hold a token other than a comment, newline or indent."""
    lines = set()
    skip = {tokenize.COMMENT, tokenize.NL, tokenize.NEWLINE, tokenize.INDENT, tokenize.DEDENT,
            tokenize.ENCODING, tokenize.ENDMARKER}
    for tok in tokenize.generate_tokens(io.StringIO(source).readline):
        if tok.type not in skip:
            lines.update(range(tok.start[0], tok.end[0] + 1))
    return lines


def docstring_lines(tree):
    out = set()
    for node in ast.walk(tree):
        if isinstance(node, (ast.Module, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) and node.body:
            first = node.body[0]
            if isinstance(first, ast.Expr) and isinstance(first.value, ast.Constant) and isinstance(first.value.value, str):
                out.update(range(first.lineno, first.end_lineno + 1))
    return out


def sizes(path):
    source = open(path, encoding="utf-8").read()
    tree = ast.parse(source)
    counted = code_lines(source) - docstring_lines(tree)
    out, owned = {}, set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            start = min([d.lineno for d in node.decorator_list] + [node.lineno])
            span = set(range(start, node.end_lineno + 1)) & counted
            span -= owned
            owned |= span
            out[node.name] = len(span)
    out["<module>"] = len(counted - owned)
    return out


def main(argv):
    files = [a for a in argv if not a.startswith("--")]
    if not files:
        print(__doc__)
        return 2
    result = {f: sizes(f) for f in files}
    if "--json" in argv:
        print(json.dumps(result, indent=1))
    else:
        for f, units in result.items():
            for name, n in units.items():
                print(f"{f}\t{name}\t{n}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
