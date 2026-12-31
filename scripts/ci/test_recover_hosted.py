"""Offline CI completion and job annotation fixtures."""

import unittest

from recover_hosted import recover


class HostedRecovery(unittest.TestCase):
    def setUp(self):
        self.run = {
            "path": ".github/workflows/ci.yml", "run_attempt": 1,
            "head_repository": {"full_name": "owner/client"},
            "event": "pull_request", "status": "completed", "conclusion": "cancelled",
            "head_sha": "head", "pull_requests": [{"number": 8}],
        }
        self.pr = {
            "state": "open", "draft": False, "base": {"ref": "main"},
            "head": {"sha": "head", "repo": {"full_name": "owner/client"}},
        }
        self.job = {
            "id": 5, "runner_id": 0, "runner_name": "", "steps": [],
            "conclusion": "cancelled",
        }
        self.jobs = {"total_count": 2, "jobs": [{"conclusion": "success"}, self.job]}
        self.responses = {
            "actions/runs/2": self.run,
            "actions/runs/2/jobs?filter=latest&per_page=100": self.jobs,
            "check-runs/5/annotations": [
                {"message": "The job was not acquired by Runner of type hosted even after multiple attempts"}
            ],
            "pulls/8": self.pr,
            "git/ref/heads/main": {"object": {"sha": "head"}},
        }
        self.writes = []

    def request(self, path, method="GET"):
        if method == "POST":
            self.writes.append(path)
            return None
        return self.responses[path]

    def check(self, expected=False):
        self.writes.clear()
        self.assertEqual(recover("owner/client", 2, 1, 3, self.request), expected)
        self.assertEqual(self.writes, ["actions/runs/2/rerun-failed-jobs"] if expected else [])

    def test_current_pull_request_and_main(self):
        self.check(True)
        self.run.update(event="push", head_branch="main")
        self.check(True)
        self.run["head_sha"] = "older"
        self.check()

    def release(self):
        self.run.update(path=".github/workflows/release.yml", event="push",
                        head_branch="v1.2.3", pull_requests=[])
        self.jobs["jobs"].append({"conclusion": "skipped"})
        self.jobs["total_count"] += 1
        self.responses["releases/latest"] = {"tag_name": "v1.2.3"}
        self.responses["commits/refs/tags/v1.2.3"] = {"sha": "head"}

    def test_unassigned_package_on_latest_unchanged_release(self):
        self.release()
        self.check(True)
        self.responses["commits/refs/tags/v1.2.3"]["sha"] = "moved"
        self.check()
        self.responses["commits/refs/tags/v1.2.3"]["sha"] = "head"
        self.responses["releases/latest"]["tag_name"] = "v1.2.4"
        self.check()

    def test_release_dispatch_and_unrelated_branches_never_retry(self):
        self.release()
        for change in ({"event": "workflow_dispatch"}, {"head_branch": "main"},
                       {"head_branch": "v1.2.3-beta"}, {"event": "pull_request"}):
            with self.subTest(change=change):
                self.responses["actions/runs/2"] = {**self.run, **change}
                self.check()

    def test_release_with_a_started_build_or_manual_cancellation_stays_put(self):
        self.release()
        self.job["steps"] = [{"name": "Build"}]
        self.check()
        self.job["steps"] = []
        self.responses["check-runs/5/annotations"] = []
        self.check()
        self.job["conclusion"] = "success"
        self.check()

    def disconnect(self):
        self.run["conclusion"] = "failure"
        self.job.update(
            runner_id=7, runner_name="Hosted Agent", runner_group_name="GitHub Actions",
            conclusion="failure",
            steps=[{"status": "completed", "conclusion": "success"},
                   {"status": "in_progress", "conclusion": None},
                   {"status": "pending", "conclusion": None}],
        )
        self.responses["check-runs/5/annotations"] = [{
            "path": ".github", "annotation_level": "failure",
            "message": "The hosted runner lost communication with the server. More details.",
        }]

    def test_hosted_disconnect_during_ci_retries_only_the_failed_jobs(self):
        self.disconnect()
        self.check(True)
        self.run.update(event="push", head_branch="main")
        self.check(True)
        self.responses["git/ref/heads/main"]["object"]["sha"] = "new"
        self.check()

    def test_disconnect_does_not_retry_a_started_release(self):
        self.disconnect()
        self.release()
        self.check()

    def test_disconnect_does_not_override_a_step_failure_or_cancellation(self):
        self.disconnect()
        self.job["steps"][0]["conclusion"] = "failure"
        self.check()
        self.disconnect()
        self.job["steps"][1].update(status="completed", conclusion="success")
        self.check()
        self.disconnect()
        self.job["conclusion"] = "cancelled"
        self.check()
        self.disconnect()
        self.job["runner_group_name"] = "private"
        self.check()
        self.disconnect()
        self.responses["check-runs/5/annotations"].append({
            "path": "main.rs", "annotation_level": "failure", "message": "compiler error",
        })
        self.check()
        self.disconnect()
        self.responses["check-runs/5/annotations"][0]["path"] = "main.rs"
        self.check()

    def test_real_failures_and_manual_cancellations_stay_visible(self):
        for change in ({"runner_id": 9}, {"steps": [{}]}, {"runner_name": "mac"}):
            with self.subTest(change=change):
                self.jobs["jobs"][1] = {**self.job, **change}
                self.check()
        self.jobs["jobs"][1] = self.job
        self.responses["check-runs/5/annotations"] = [{"message": "Cancelled by user"}]
        self.check()

    def test_partial_results_and_mixed_failures(self):
        self.jobs["total_count"] += 1
        self.check()
        self.jobs["jobs"].append({**self.job, "conclusion": "failure", "runner_id": 7})
        self.check()

    def test_skip_other_runs_and_expired_attempts(self):
        for change in (
            {"run_attempt": 2}, {"status": "in_progress"}, {"conclusion": "success"},
            {"path": ".github/workflows/release.yml"}, {"event": "workflow_dispatch"},
            {"head_repository": {"full_name": "fork/client"}}, {"pull_requests": []},
        ):
            with self.subTest(change=change):
                self.responses["actions/runs/2"] = {**self.run, **change}
                self.check()
        self.assertFalse(recover("owner/client", 2, 3, 3, self.request))
        self.assertEqual(self.writes, [])

    def test_skip_new_push_or_closed_pull_request(self):
        for change in (
            {"state": "closed"}, {"draft": True}, {"base": {"ref": "other"}},
            {"head": {**self.pr["head"], "sha": "new"}},
        ):
            with self.subTest(change=change):
                self.responses["pulls/8"] = {**self.pr, **change}
                self.check()

    def test_manual_rerun_during_annotation_lookup(self):
        def another_attempt(path, method="GET"):
            if path == "pulls/8":
                self.responses["actions/runs/2"] = {**self.run, "run_attempt": 2}
            return self.request(path, method)

        self.assertFalse(recover("owner/client", 2, 1, 3, another_attempt))
        self.assertEqual(self.writes, [])


if __name__ == "__main__":
    unittest.main()
