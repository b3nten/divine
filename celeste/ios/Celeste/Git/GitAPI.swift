import Foundation

// Wire models and endpoint paths for the remote Git tab.
//
// Property names mirror the server's snake_case keys because Remote encodes
// and decodes with default strategies. See crates/celeste-server/src/transport/git.rs.

struct GitStatusReport: Decodable {
    let is_repo: Bool
    let message: String?
    let repo: GitRepoStatus?
    let files: [GitFileStatus]
    let truncated: Bool
}

struct GitRepoStatus: Decodable, Hashable {
    let name: String
    let branch: String?
    let head: String?
    let head_subject: String?
    let upstream: String?
    let ahead: Int
    let behind: Int
    let unborn: Bool
    let detached: Bool
    let operation: String?
    let staged: Int
    let unstaged: Int
    let untracked: Int
    let conflicted: Int

    var branchLabel: String {
        if let branch, !branch.isEmpty { return branch }
        return detached ? "Detached HEAD" : "No branch"
    }

    /// Tracked edits plus untracked files.
    var changeCount: Int { unstaged + untracked }
}

struct GitDiffStat: Decodable, Hashable {
    let additions: Int
    let deletions: Int
    let binary: Bool
}

struct GitFileStatus: Decodable, Identifiable, Hashable {
    let path: String
    let orig_path: String?
    let staged: String?
    let unstaged: String?
    let conflicted: Bool
    let staged_stat: GitDiffStat?
    let unstaged_stat: GitDiffStat?

    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    var directory: String {
        let dir = (path as NSString).deletingLastPathComponent
        return dir.isEmpty ? "" : dir
    }
    var isUntracked: Bool { unstaged == "untracked" }
}

struct GitDiffResponse: Decodable {
    let path: String
    let orig_path: String?
    let scope: String
    let status: String
    let binary: Bool
    let truncated: Bool
    let additions: Int
    let deletions: Int
    let hunks: [GitHunk]
    let note: String?
}

struct GitHunk: Decodable {
    let header: String
    let old_start: Int
    let old_lines: Int
    let new_start: Int
    let new_lines: Int
    let lines: [GitDiffLine]
}

struct GitDiffLine: Decodable {
    let kind: String
    let old: Int?
    let new: Int?
    let text: String
}

struct GitLogResponse: Decodable {
    let commits: [GitCommit]
    let has_more: Bool
}

struct GitCommit: Decodable, Identifiable, Hashable {
    let hash: String
    let short: String
    let author: String
    let email: String
    let date: Int64
    let subject: String
    let refs: [String]
    let parents: [String]

    var id: String { hash }
    var dateValue: Date { Date(timeIntervalSince1970: TimeInterval(date)) }
    var isMerge: Bool { parents.count > 1 }
    var hasHead: Bool {
        refs.contains { $0 == "HEAD" || $0.hasPrefix("HEAD -> ") }
    }
}

struct GitCommitDetail: Decodable {
    let commit: GitCommit
    let body: String
    let committer: String
    let committed: Int64
    let files: [GitCommitFile]
    let truncated: Bool
}

struct GitCommitFile: Decodable, Identifiable, Hashable {
    let path: String
    let orig_path: String?
    let status: String
    let additions: Int
    let deletions: Int
    let binary: Bool

    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    var directory: String {
        let dir = (path as NSString).deletingLastPathComponent
        return dir.isEmpty ? "" : dir
    }
}

struct GitBranchesResponse: Decodable {
    let branches: [GitBranch]
}

struct GitBranch: Decodable, Identifiable, Hashable {
    let name: String
    let current: Bool
    let head: String
    let upstream: String?
    let track: String?
    let updated: Int64
    let subject: String

    var id: String { name }
    var updatedDate: Date { Date(timeIntervalSince1970: TimeInterval(updated)) }
}

struct GitPathsRequest: Encodable {
    let paths: [String]
    let all: Bool
}

struct GitCommitRequest: Encodable {
    let message: String
    let amend: Bool
}

struct GitCommitResult: Decodable {
    let hash: String
    let status: GitStatusReport
}

struct GitSwitchRequest: Encodable {
    let branch: String
    let create: Bool
}

struct GitEmptyRequest: Encodable {}

enum GitAPI {
    static func base(_ workspace: Workspace) -> String {
        "/v3/workspaces/\(workspace.id)/git"
    }

    static func status(_ workspace: Workspace) -> String {
        "\(base(workspace))/status"
    }

    static func diff(
        _ workspace: Workspace,
        path: String,
        scope: String,
        commit: String? = nil
    ) -> String {
        var params = "path=\(query(path))&scope=\(query(scope))"
        if let commit, !commit.isEmpty {
            params += "&commit=\(query(commit))"
        }
        return "\(base(workspace))/diff?\(params)"
    }

    static func stage(_ workspace: Workspace) -> String {
        "\(base(workspace))/stage"
    }

    static func unstage(_ workspace: Workspace) -> String {
        "\(base(workspace))/unstage"
    }

    static func discard(_ workspace: Workspace) -> String {
        "\(base(workspace))/discard"
    }

    static func commit(_ workspace: Workspace) -> String {
        "\(base(workspace))/commit"
    }

    static func switchBranch(_ workspace: Workspace) -> String {
        "\(base(workspace))/switch"
    }

    static func initialize(_ workspace: Workspace) -> String {
        "\(base(workspace))/init"
    }

    static func branches(_ workspace: Workspace) -> String {
        "\(base(workspace))/branches"
    }

    static func log(_ workspace: Workspace, limit: Int, skip: Int) -> String {
        "\(base(workspace))/log?limit=\(limit)&skip=\(skip)"
    }

    static func commitDetail(_ workspace: Workspace, hash: String) -> String {
        "\(base(workspace))/commits/\(query(hash))"
    }

    /// Percent-encode a value for use in a query or path segment. `+`, `&`,
    /// `=`, `#` and `%` must be escaped; slashes stay readable in queries.
    static func query(_ value: String) -> String {
        var allowed = CharacterSet.urlQueryAllowed
        allowed.remove(charactersIn: "&+=?#%")
        return value.addingPercentEncoding(withAllowedCharacters: allowed) ?? value
    }
}
