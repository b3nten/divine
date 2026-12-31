#if canImport(UIKit)
import UIKit

/// Small, dependency-free syntax colouring for the plain-text editor.
///
/// One regular expression per language family matches comments, strings,
/// numbers and keywords. Colours are system colours so both appearances work.
/// Only the visible slice of large documents is scanned; small documents are
/// scanned in one pass so multi-line constructs stay accurate.
struct SyntaxHighlighter {
    /// Documents up to this many UTF-16 units are highlighted in one pass.
    static let fullScanLimit = 64 * 1024

    private let regex: NSRegularExpression

    init?(fileName: String) {
        guard let language = Language(fileName: fileName) else { return nil }
        let pattern = "(?<comment>\(language.commentPattern))"
            + "|(?<string>\(language.stringPattern))"
            + "|(?<number>\(language.numberPattern))"
            + "|(?<keyword>\(language.keywordPattern))"
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return nil }
        self.regex = regex
    }

    /// Recolour `range` of `storage` (comments, strings, numbers, keywords)
    /// without touching the text or the selection.
    func apply(to storage: NSTextStorage, range: NSRange) {
        let text = storage.string as NSString
        let safe = NSIntersectionRange(range, NSRange(location: 0, length: text.length))
        guard safe.length > 0 else { return }
        let substring = text.substring(with: safe)
        let matches = regex.matches(
            in: substring,
            options: [],
            range: NSRange(location: 0, length: (substring as NSString).length)
        )
        storage.beginEditing()
        storage.addAttribute(.foregroundColor, value: UIColor.label, range: safe)
        for match in matches {
            let color: UIColor
            if match.range(withName: "comment").location != NSNotFound {
                color = .secondaryLabel
            } else if match.range(withName: "string").location != NSNotFound {
                color = .systemRed
            } else if match.range(withName: "number").location != NSNotFound {
                color = .systemBlue
            } else if match.range(withName: "keyword").location != NSNotFound {
                color = .systemPurple
            } else {
                continue
            }
            let token = NSRange(location: safe.location + match.range.location, length: match.range.length)
            storage.addAttribute(.foregroundColor, value: color, range: token)
        }
        storage.endEditing()
    }
}

// MARK: - Languages

private extension SyntaxHighlighter {
    enum Language {
        case swift, rust, javascript, python, ruby, go, cFamily, shell, sql, config, json, markdown

        init?(fileName: String) {
            let lower = fileName.lowercased()
            let ext = (fileName as NSString).pathExtension.lowercased()
            switch lower {
            case "makefile", "dockerfile", "justfile", "gemfile", "rakefile", "procfile", "cmakelists.txt":
                self = .shell
                return
            default:
                break
            }
            switch ext {
            case "swift": self = .swift
            case "rs": self = .rust
            case "js", "mjs", "cjs", "jsx", "ts", "tsx": self = .javascript
            case "py", "pyw": self = .python
            case "rb": self = .ruby
            case "go": self = .go
            case "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "m", "mm", "java", "kt", "kts",
                 "cs", "scala", "dart", "zig", "css", "scss", "less", "vue", "svelte":
                self = .cFamily
            case "sh", "bash", "zsh", "fish", "mk": self = .shell
            case "sql", "lua", "hs", "elm": self = .sql
            case "json", "jsonl": self = .json
            case "yaml", "yml", "toml", "ini", "cfg", "conf", "env", "pl", "r": self = .config
            case "md", "markdown": self = .markdown
            default: return nil
            }
        }

        var commentPattern: String {
            switch self {
            case .python, .ruby, .shell, .config:
                #"#[^\n]*"#
            case .sql:
                #"--[^\n]*|/\*[\s\S]*?\*/"#
            case .json:
                #"(?!x)x"#
            case .markdown:
                #"(?m:^[ \t]{0,3}>[^\n]*)"#
            case .swift, .rust, .javascript, .go, .cFamily:
                #"//[^\n]*|/\*[\s\S]*?\*/"#
            }
        }

        var stringPattern: String {
            switch self {
            case .markdown:
                #"`[^`\n]*`"#
            default:
                #""(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"#
            }
        }

        var numberPattern: String {
            switch self {
            case .markdown:
                #"\[[^\]\n]*\]\([^)\n]*\)"#
            default:
                #"\b(?:0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)\b"#
            }
        }

        var keywordPattern: String {
            switch self {
            case .swift:
                Self.words(SyntaxHighlighter.swiftKeywords) + #"|@[A-Za-z_][A-Za-z0-9_]*"#
            case .rust:
                Self.words(SyntaxHighlighter.rustKeywords) + #"|#!?\[[^\]\n]*\]"#
            case .javascript:
                Self.words(SyntaxHighlighter.javascriptKeywords) + #"|@[A-Za-z_][A-Za-z0-9_]*"#
            case .python:
                Self.words(SyntaxHighlighter.pythonKeywords) + #"|@[A-Za-z_][A-Za-z0-9_]*"#
            case .ruby:
                Self.words(SyntaxHighlighter.rubyKeywords)
            case .go:
                Self.words(SyntaxHighlighter.goKeywords)
            case .cFamily:
                Self.words(SyntaxHighlighter.cKeywords) + #"|@[A-Za-z_][A-Za-z0-9_]*"#
            case .shell:
                Self.words(SyntaxHighlighter.shellKeywords)
            case .sql:
                #"(?i:"# + Self.words(SyntaxHighlighter.sqlKeywords) + ")"
            case .config:
                Self.words(SyntaxHighlighter.configKeywords)
            case .json:
                Self.words(["true", "false", "null"])
            case .markdown:
                #"(?m:^#{1,6}[^\n]*)"#
            }
        }

        static func words(_ list: [String]) -> String {
            #"\b(?:"# + list.joined(separator: "|") + #")\b"#
        }
    }
}

// MARK: - Keyword tables

private extension SyntaxHighlighter {
    static let swiftKeywords = [
        "actor", "any", "as", "associatedtype", "async", "await", "break", "case", "catch",
        "class", "consuming", "continue", "convenience", "default", "defer", "deinit", "do",
        "dynamic", "else", "enum", "extension", "fallthrough", "false", "fileprivate", "final",
        "for", "func", "get", "guard", "if", "import", "in", "indirect", "infix", "init", "inout",
        "internal", "is", "isolated", "lazy", "let", "macro", "mutating", "nil", "nonisolated",
        "nonmutating", "open", "operator", "optional", "override", "package", "postfix",
        "precedencegroup", "prefix", "private", "protocol", "public", "repeat", "required",
        "rethrows", "return", "self", "Self", "set", "some", "static", "struct", "subscript",
        "super", "switch", "throw", "throws", "true", "try", "typealias", "unowned", "unsafe",
        "var", "weak", "where", "while", "yield",
    ]

    static let rustKeywords = [
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "true", "type", "unsafe", "use", "where", "while", "yield",
    ]

    static let javascriptKeywords = [
        "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
        "debugger", "default", "delete", "do", "else", "enum", "export", "extends", "false",
        "finally", "for", "from", "function", "get", "if", "implements", "import", "in",
        "instanceof", "interface", "let", "new", "null", "of", "return", "set", "static", "super",
        "switch", "this", "throw", "true", "try", "typeof", "undefined", "var", "void", "while",
        "with", "yield",
    ]

    static let pythonKeywords = [
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
        "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
        "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
        "try", "while", "with", "yield",
    ]

    static let rubyKeywords = [
        "alias", "and", "begin", "break", "case", "class", "def", "do", "else", "elsif", "end",
        "ensure", "false", "for", "if", "in", "module", "next", "nil", "not", "or", "redo",
        "require", "rescue", "retry", "return", "self", "super", "then", "true", "undef",
        "unless", "until", "when", "while", "yield",
    ]

    static let goKeywords = [
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough",
        "false", "for", "func", "go", "goto", "if", "import", "interface", "map", "nil",
        "package", "range", "return", "select", "struct", "switch", "true", "type", "var",
    ]

    static let cKeywords = [
        "auto", "bool", "break", "case", "catch", "char", "class", "const", "constexpr",
        "continue", "default", "delete", "do", "double", "else", "enum", "explicit", "export",
        "extern", "false", "final", "float", "for", "friend", "goto", "if", "inline", "int",
        "interface", "long", "namespace", "new", "noexcept", "null", "nullptr", "operator",
        "override", "package", "private", "protected", "public", "register", "return", "short",
        "signed", "sizeof", "static", "struct", "super", "switch", "template", "this", "throw",
        "true", "try", "typedef", "typename", "union", "unsigned", "using", "virtual", "void",
        "volatile", "while",
    ]

    static let shellKeywords = [
        "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if",
        "in", "local", "readonly", "return", "select", "then", "time", "until", "while",
    ]

    static let sqlKeywords = [
        "AND", "AS", "ASC", "BY", "CASE", "CREATE", "DELETE", "DESC", "DISTINCT", "DROP",
        "ELSE", "END", "FALSE", "FROM", "GROUP", "HAVING", "IN", "INDEX", "INSERT", "INTO",
        "IS", "JOIN", "LEFT", "LIKE", "LIMIT", "NOT", "NULL", "ON", "OR", "ORDER", "OUTER",
        "PRIMARY", "SELECT", "SET", "TABLE", "THEN", "TRUE", "UNION", "UPDATE", "VALUES",
        "VIEW", "WHEN", "WHERE",
    ]

    static let configKeywords = ["true", "false", "null", "yes", "no", "on", "off"]
}
#endif
