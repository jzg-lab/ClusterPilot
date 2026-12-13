// Run against disposable local peers with the real Pi extension and no model.
import register from "./clusterpilot.ts";
import assert from "node:assert/strict";

const tools = new Map();
register({ registerTool(tool) { tools.set(tool.name, tool); } });
assert.equal(tools.has("clusterpilot_bootstrap"), false);
const list = await tools.get("clusterpilot_projects").execute("list", {});
assert.equal(list.isError, false);
assert.deepEqual(list.details.projects.map(p => [p.project, p.node]), [["ClusterPilot", "Mac"], ["Other", "Mac"]]);
const revision = tools.get("clusterpilot_revision");
for (const malformed of [{project:"../bad"}, {project:"ClusterPilot",node:"a/b"}]) {
  assert.throws(() => revision.execute("bad", malformed), /Invalid project/);
}
for (const args of [{project:"ClusterPilot"}, {project:"ClusterPilot", node:"Mac"}]) {
  const result = await revision.execute("sample", args);
  assert.equal(result.isError, false);
  assert.deepEqual(result.details, JSON.parse(result.content[0].text));
  assert.equal(result.details.node, "Mac");
  assert.equal(result.details.revision.branch, null);
  assert.match(result.details.revision.commit, /^[0-9a-f]{40}$/);
}
const projects = tools.get("clusterpilot_projects");
for(const args of [{node:"Mac"},{project:"ClusterPilot"},{node:"../Mac",project:"A"}]){
  assert.throws(()=>projects.execute("invalid",args),/both project and node/);
}
const history = await projects.execute("history",{node:"Mac",project:"ClusterPilot"});
assert.equal(history.isError,false);
assert.equal(history.details.rows[0].change,"unchanged");
assert.equal(history.details.rows[0].request_id,history.details.last_success.request_id);
assert(history.details.rows.some(row=>row.result==="unreachable"&&!row.revision));
const missing = await revision.execute("missing", {project:"Other"});
assert.equal(missing.isError, true);
assert.equal(missing.details.error, "project_unavailable");
