"""Retry CI only when GitHub could not allocate any of the unsuccessful jobs."""

import json
import os
import subprocess


def api(path, method="GET"):
    endpoint = f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"
    result = subprocess.check_output(["gh", "api", "--method", method, endpoint])
    return json.loads(result) if result.strip() else None


def current(run, repo, request):
    head = run["head_sha"]
    if run["event"] == "push":
        return run["head_branch"] == "main" and request("git/ref/heads/main")["object"]["sha"] == head
    if run["event"] != "pull_request" or len(run["pull_requests"]) != 1:
        return False
    number = int(run["pull_requests"][0]["number"])
    pr = request(f"pulls/{number}")
    return (
        pr["state"] == "open"
        and not pr["draft"]
        and pr["base"]["ref"] == "main"
        and pr["head"]["sha"] == head
        and pr["head"]["repo"]["full_name"] == repo
    )


def unassigned(job, request):
    if job["conclusion"] not in ("cancelled", "failure"):
        return False
    if job["runner_id"] or job["runner_name"] or job["steps"]:
        return False
    notes = request(f"check-runs/{job['id']}/annotations")
    return any("not acquired by Runner of type hosted" in note["message"] for note in notes)


def recover(repo, run_id, attempt, limit, request=api):
    """Run once per completion. A newer attempt or a new commit supersedes this event."""
    if not 0 < attempt < limit:
        return False
    url = f"actions/runs/{run_id}"
    run = request(url)
    if (
        run["path"] != ".github/workflows/ci.yml"
        or run["head_repository"]["full_name"] != repo
        or run["run_attempt"] != attempt
        or run["status"] != "completed"
        or run["conclusion"] not in ("cancelled", "failure")
    ):
        return False

    page = request(f"{url}/jobs?filter=latest&per_page=100")
    if len(page["jobs"]) != page["total_count"]:
        return False
    failed = [job for job in page["jobs"] if job["conclusion"] != "success"]
    if not failed or not all(unassigned(job, request) for job in failed):
        return False
    if not current(run, repo, request):
        return False
    latest = request(url)
    if latest["run_attempt"] != attempt or latest["status"] != "completed":
        return False
    request(f"{url}/rerun-failed-jobs", "POST")
    return True


if __name__ == "__main__":
    restarted = recover(
        os.environ["GITHUB_REPOSITORY"],
        int(os.environ["RUN_ID"]),
        int(os.environ["ATTEMPT"]),
        int(os.environ["MAX_ATTEMPTS"]),
    )
    print("GitHub accepted the retry." if restarted else "No CI retry was needed.")
