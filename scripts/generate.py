"""Record SDK requests from the pinned CLI with transport replaced in-process."""
import csv
import io
import click.testing
from urllib3.response import HTTPResponse
import ast
import inspect
import json
import multiprocessing as mp
import os
from pathlib import Path
import re
import socket
import sys
import tempfile
import warnings
from collections import Counter, defaultdict
from unittest.mock import patch
from urllib.parse import urlsplit

from click.testing import CliRunner
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from oci._vendor import requests
from oci_cli.cli import cli
from oci_cli.cli_clients import CLIENT_MAP, MODULE_TO_TYPE_MAPPINGS
from oci_cli.dynamic_loader import load_service, load_service_dir

import operations
from custom import analyze, delegate
from inventory import classify
import parameters
from reference_versions import require_reference_or_exit

ROOT = Path(__file__).resolve().parents[1]


def setup(home):
    os.environ["HOME"] = str(home)
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    (home / ".oci").mkdir()
    (home / "key").write_bytes(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                                 serialization.NoEncryption()) + b"OCI_API_KEY\n")
    (home / ".oci/config").write_text(
        f"[DEFAULT]\nregion=us-ashburn-1\nuser=ocid1.user.oc1..example\ntenancy=ocid1.tenancy.oc1..example\n"
        f"fingerprint={':'.join(['00'] * 16)}\nkey_file={home}/key\n")
    for path in [home / "key", home / ".oci/config"]:
        path.chmod(0o600)


def capture(argv, body, op, *, accepted=False, lookup_db_home=False, database_list=False,
            lookup_rover_node=False, input_text=None):
    seen = []
    payloads = []
    headers = {}
    accepts = []
    write_wait = "--wait-for-state" in argv and op["method"] in ("POST", "PUT", "PATCH")
    waiting = "--wait-for-state" in argv and ("--force" in argv or write_wait)
    work = waiting and "work_poll" in op
    if work or write_wait:
        wire = "status" if op.get("state_field") == "status" else "lifecycleState"
        result_body = {wire: argv[argv.index("--wait-for-state")+1]}
    pages = "--all" in argv
    second = json.loads(json.dumps(body)) if pages else None
    if pages:
        item = second[0] if isinstance(second, list) else second["items"][0]
        item["id"] = "second"

    def intercept(session, request, **kwargs):
        url = urlsplit(request.url)
        payload = request.body or ""
        if hasattr(payload, "read"):
            payload = payload.read()
        payloads.append(payload.decode() if isinstance(payload, bytes) else payload)
        for header, _ in op["headers"]:
            if header in request.headers:
                headers[header] = request.headers[header]
        seen.append((request.method, url.path + ("?" + url.query if url.query else "")))
        accepts.append(request.headers.get("accept"))
        response = requests.Response()
        response.status_code = 200
        response.headers['content-type'] = 'application/json'
        if database_list and url.path == "/20160918/dbHomes":
            response._content = b'[{"id":"example-home"}]'
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if lookup_db_home and len(seen) == 1:
            response._content = b'{"dbHomeId":"example-home"}'
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if lookup_rover_node and len(seen) == 1:
            response._content = (
                b'{"compartmentId":"example-compartment","nodeWorkloads":[{"workloadType":"BUCKET",'
                b'"id":"prior-bucket","name":"prior-bucket","compartmentId":"prior-compartment"}]}'
            )
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if accepted and request.method == "POST":
            response.status_code = 202
            response.headers["opc-work-request-id"] = "work-example"
            response._content = b""
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if write_wait and work and request.method != "GET":
            response.headers["opc-work-request-id"] = "work-example"
        if (work or write_wait) and request.method == "GET":
            response._content = json.dumps(result_body).encode()
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if waiting and request.method == "GET":
            response.status_code = 404
            response._content = b'{"code":"NotFound","message":"absent"}'
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if request.method == "DELETE" and not request.body and op["response"] == "Empty":
            if work:
                response.headers["opc-work-request-id"] = "work-example"
            response.status_code = 204
            response._content = b""
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if request.method == "HEAD":
            response.headers["etag"] = "example-etag"
            response._content = b""
            response._content_consumed = True
            response.url, response.request = request.url, request
            return response
        if isinstance(body, bytes):
            response.headers["content-type"] = "application/octet-stream"
            response.headers["content-length"] = str(len(body))
            response.raw = HTTPResponse(body=io.BytesIO(body), preload_content=False)
            return response
        if pages and len(seen) == 1:
            response.headers["opc-next-page"] = "next"
        response._content = json.dumps(second if pages and len(seen) > 1 else body).encode()
        response._content_consumed = True
        response.url, response.request = request.url, request
        return response

    with patch.object(click.testing.BytesIOCopy, "close", lambda self: None), patch.object(click.testing._NamedTextIOWrapper, "close", lambda self: self.flush()), patch.object(requests.Session, "send", intercept), patch.object(socket.socket, "connect", side_effect=AssertionError("network disabled")):
        result = CliRunner().invoke(cli, argv + ["--endpoint", "http://127.0.0.1:1"],
                                    prog_name="oci", input=input_text)
    if lookup_db_home:
        if result.exit_code or result.stderr or [method for method, _ in seen] != ["GET", "GET"]:
            return None
        request = dict(path=seen[0][1], reply={"dbHomeId": "example-home"},
                       pages=[dict(path=seen[1][1], status=200, reply=body)])
        return dict(argv=argv, request=request, stdout=result.stdout, stderr="", exitCode=0)
    if database_list:
        if result.exit_code or result.stderr or len(seen) != 2:
            return None
        request = dict(path=seen[0][1], reply=[{"id":"example-home"}],
                       pages=[dict(path=seen[1][1], status=200, reply=body)])
        return dict(argv=argv, request=request, stdout=result.stdout, stderr="", exitCode=0)
    if lookup_rover_node:
        if result.exit_code or result.stderr or len(seen) != 2:
            return None
        request = dict(
            path=seen[0][1], reply={"compartmentId": "example-compartment", "nodeWorkloads": [
                {"workloadType": "BUCKET", "id": "prior-bucket", "name": "prior-bucket",
                 "compartmentId": "prior-compartment"}
            ]},
            pages=[dict(path=seen[1][1], method=seen[1][0], body=payloads[1],
                        status=200, reply=body)],
        )
        return dict(argv=argv, request=request, stdout=result.stdout, stderr="", exitCode=0)
    if write_wait:
        if result.exit_code or len(seen) != 2 or seen[1][0] != "GET":
            return None
        request = dict(path=seen[0][1], reply=body, method=seen[0][0], body=payloads[0],
                       pages=[dict(path=seen[1][1],reply=result_body,status=200)])
        if work:
            request["work"] = "work-example"
        if not payloads[0]:
            op["no_payload"] = True
        return dict(argv=argv, request=request, stdout=result.stdout,stderr=result.stderr,exitCode=0)
    if waiting and op.get("unavailable_waiter"):
        if result.exit_code or len(seen)!=1:
            return None
        return dict(argv=argv,request=dict(path=seen[0][1],method="DELETE",status=204,reply=None),
                    stdout=result.stdout, stderr=result.stderr, exitCode=0)
    if work:
        if result.exit_code or len(seen)!=2 or [m for m,_ in seen] != ["DELETE","GET"]:
            return None
        request = dict(path=seen[0][1], reply=None, method="DELETE", status=204, work="work-example",
                       pages=[dict(path=seen[1][1], reply=result_body, status=200)])
        return dict(argv=argv,request=request,stdout=result.stdout,stderr=result.stderr,exitCode=0)
    if waiting:
        if result.exit_code or len(seen) != 2 or seen[0][0] != "DELETE" or seen[1][0] != "GET":
            return None
        request = dict(path=seen[0][1], reply=None, method="DELETE", status=204,
                       pages=[dict(path=seen[1][1], reply={"code":"NotFound","message":"absent"},status=404)])
        return dict(argv=argv, request=request, stdout=result.stdout, stderr=result.stderr, exitCode=0)
    if result.exit_code or len(seen) != (2 if pages else 1):
        return None
    if (result.stderr and op["response"] != "ObjectRestoreStatus" and op.get("name") != "restore_objects"
            and result.stderr != "Unable to wait for the work request to enter the specified state\n"):
        return None
    method, path = seen[0]
    if pages:
        assert all(verb == "GET" for verb, _ in seen)
        request = dict(path=path, reply=body, next="next", pages=[dict(path=seen[1][1], reply=second)])
        assert accepts[0] == accepts[1]
        if accepts[0] and accepts[0] != "application/json":
            op["accept"] = accepts[0]
            request["headers"] = {"accept": accepts[0]}
        return dict(argv=argv, request=request, stdout=result.stdout, stderr=result.stderr, exitCode=0)
    if isinstance(body, bytes) and method == "POST" and result.stdout_bytes == body:
        if not payloads[0]:
            op["no_payload"] = True
        return dict(argv=argv,request=dict(method=method,body=payloads[0],path=path,binary=list(body),reply=None,preflight=False),
                    stdoutBytes=list(body),stdout="",stderr="",exitCode=0)
    if isinstance(body, bytes) and method == "GET" and result.stdout_bytes == body:
        return dict(argv=argv, request=dict(path=path, binary=list(body), reply=None, preflight=False),
                    stdoutBytes=list(body), stdout="", stderr="", exitCode=0)
    if method == "DELETE" and result.stdout:
        return dict(argv=argv, request=dict(path=path, reply=body, method="DELETE", status=200), stdout=result.stdout,stderr=result.stderr,exitCode=0)
    if method == "DELETE" and not result.stdout:
        return dict(argv=argv, request=dict(path=path, reply=None, method="DELETE", status=204),
                    stdout="", stderr=result.stderr, exitCode=0)
    if method == "HEAD":
        return dict(argv=argv, request=dict(path=path, reply=None, method="HEAD", etag="example-etag"),
                    stdout=result.stdout, stderr=result.stderr, exitCode=0)
    if method in ("POST","PUT","PATCH"):
        if not payloads[0]:
            op["no_payload"] = True
        elif not op.get("payload") and not op.get("upload") and not payloads[0].startswith("{"):
            return None
        metadata = dict(status=202, work="work-example") if accepted else {}
        return dict(argv=argv, request=dict(path=path, reply=body, method=method, body=payloads[0], **metadata,
                    **({"headers": headers} if headers else {})),stdout=result.stdout,stderr=result.stderr,exitCode=0)
    if method != "GET" or (result.stdout and not result.stdout.startswith("{")):
        return None
    if accepts[0] and accepts[0] != "application/json":
        op["accept"] = accepts[0]
        headers["accept"] = accepts[0]
    return dict(argv=argv, request=dict(path=path, reply=body, **({"headers": headers} if headers else {})), stdout=result.stdout, stderr=result.stderr, exitCode=0)


def fields(model):
    instance = model()
    return [(wire, name.replace("_", "-"), instance.swagger_types[name])
            for name, wire in instance.attribute_map.items() if hasattr(instance, name)]


def variants(model, mapping):
    if not hasattr(model, "get_subtype"):
        return {}
    nodes = list(operations.nodes(model.get_subtype))
    key = next(node.slice.value for node in nodes if isinstance(node, ast.Subscript)
               and isinstance(node.slice, ast.Constant))
    choices = {}
    for node in nodes:
        if isinstance(node, ast.Compare) and isinstance(node.comparators[0], ast.Constant):
            kind = node.comparators[0].value
            subtype = mapping[model.get_subtype({key: kind})]
            choices[kind] = fields(subtype)
    return {"discriminator": key, "variants": choices}


def bind_waiter(command, row, client, op, rename):
    calls = [node for node in operations.nodes(inspect.unwrap(command.callback))
             if isinstance(node, ast.Call) and getattr(node.func, "attr", None) == "wait_until"]
    if not calls:
        return "missing poll method"
    call = calls[0]
    getter = call.args[1]
    method = getter.func.attr
    spec = row["spec"]
    # Some callbacks rebind client or construct a work-request client before waiting.
    bindings = sorted((n.lineno, n.value) for n in operations.nodes(inspect.unwrap(command.callback))
                      if isinstance(n,ast.Assign) and isinstance(n.value,ast.Call)
                      and getattr(n.value.func,"attr",None)=="build_client"
                      and ast.unparse(n.targets[0])==ast.unparse(getter.func.value) and n.lineno<call.lineno)
    if bindings:
        spec, service = [ast.literal_eval(arg) for arg in bindings[-1][1].args[:2]]
        if spec not in CLIENT_MAP:
            load_service_dir(spec)
        client = CLIENT_MAP[spec][service]
    if not hasattr(client, method):
        op["unavailable_waiter"] = True
        return None
    work = "opc-work-request-id" in ast.unparse(getter)
    if work or row["verb"] != "DELETE":
        poll = operations.operation(client, method)
        if poll["method"] != "GET":
            return "external poll"
        model = MODULE_TO_TYPE_MAPPINGS[spec][poll["response"]]
        poll["model"] = fields(model)
        poll["response"] = "Model"
        if not work:
            if row["operation"] == "cancel_enrichment_job":
                poll["path_params"] = [(wire, rename.get(source, source)) for wire, source in poll["path_params"]]
                poll.update(query=[], headers=[])
                op["resource_poll"] = poll
                return None
            if len(poll["path_params"]) != 1:
                signature = inspect.signature(getattr(client, method))
                missing = [param.name for param in list(signature.parameters.values())[2:]
                           if param.default is inspect.Parameter.empty and param.kind == param.POSITIONAL_OR_KEYWORD]
                if not missing:
                    return "unresolved resource getter"
                names = [repr(name) for name in missing]
                description = names[0] if len(names)==1 else ", ".join(names[:-1]) + (" and " if len(names)==2 else ", and ") + names[-1]
                suffix = "" if len(names)==1 else "s"
                op["resource_error"] = f"TypeError: {client.__name__}.{method}() missing {len(names)} required positional argument{suffix}: {description}"
            poll["path_params"] = [(wire, "resource_id") for wire,_ in poll["path_params"]]
            poll.update(query=[], headers=[])
            op["resource_poll"] = poll
            return None
        if len(poll["path_params"]) > 1:
            # The generated callback supplies just the work ID to a two-argument getter.
            op["work_error"] = (f"TypeError: {client.__name__}.{method}() missing 1 required "
                                "positional argument: 'work_request_id'")
        poll["path_params"] = [(wire, "work_request_id") for wire, _ in poll["path_params"]]
        poll.update(query=[], headers=[])
        op["work_poll"] = poll
        op["state_field"] = call.args[2].value.replace("_", "-")
        return None
    if not any(k.arg == "succeed_on_not_found" for k in call.keywords):
        return "strict lifecycle waiter"
    poll = operations.operation(client, method)
    if poll["method"] != "GET":
        return "external poll"
    names = list(inspect.signature(getattr(client, method)).parameters)[1:]
    bind = {name: arg.id for name, arg in zip(names, getter.args) if isinstance(arg, ast.Name)}
    bind.update({arg.arg: arg.value.id for arg in getter.keywords if isinstance(arg.value, ast.Name)})
    bind = {key: rename.get(name, name) for key, name in bind.items()}
    poll["path_params"] = [(key, bind[name]) for key, name in poll["path_params"]]
    poll["query"] = [(key, bind[name]) for key, name in poll["query"] if name in bind]
    poll["headers"] = []
    poll["response"] = "Json"
    op["delete_poll"] = poll
    return None


def write_fields(command, options, variable="_details"):
    params = {p["name"]: p for p in options}
    fields = []
    assignments = [n for n in operations.nodes(inspect.unwrap(command.callback)) if isinstance(n, ast.Assign)]
    for node in sorted(assignments, key=lambda n:n.lineno):
        dest = node.targets[0]
        parts = []
        while isinstance(dest, ast.Subscript) and isinstance(dest.slice, ast.Constant):
            parts.insert(0,dest.slice.value)
            dest = dest.value
        if not parts or not isinstance(dest, ast.Name) or dest.id != variable:
            continue
        wire = ".".join(parts)
        value = node.value
        if isinstance(value, ast.Call) and ast.unparse(value.func) == "ipxe_script_file.read":
            source, kind = "ipxe_script_file", "file"
        elif isinstance(value, ast.Dict) and not value.keys:
            source, kind = "", "object"
        elif isinstance(value, ast.Constant) and isinstance(value.value, str):
            source, kind = value.value, "literal"
        elif isinstance(value, ast.Call) and getattr(value.func, "attr", None) == "parse_json_parameter":
            source, kind = value.args[1].id, "json"
        elif variable == "details" and isinstance(value, ast.Name) and value.id == "_source_encryption_key_location_details":
            source, kind = "hsm_password", "external_key"
        elif isinstance(value, ast.Name) and value.id in params:
            source = value.id
            kind = {"boolean": "bool", "integer": "int", "float": "float"}.get(params[source]["type"], "str")
        else:
            return None
        if kind == "json" and params.get(source, {}).get("multiple"):
            kind = "strings"
        fields.append((wire,source,kind))
    # The CLI assigns discriminator constants last. Replacing a value keeps its insertion order.
    return list({field[0]: field for field in fields}.values())


def nested_fields(fn, options):
    """Trace dict builders passed to generated JSON options."""
    types = {p["name"]: p["type"] for p in options}
    parts, targets = defaultdict(list), {}
    tree = list(operations.nodes(fn))
    # Click passes every declared keyword, including absent values. A guard
    # checking only membership writes null, unlike a separate non-None check.
    membership = {child for branch in tree if isinstance(branch, ast.If)
                  and isinstance(branch.test, ast.Compare)
                  and isinstance(branch.test.ops[0], ast.In)
                  and ast.unparse(branch.test.comparators[0]) == "kwargs"
                  for child in branch.body}
    for node in sorted((n for n in tree if isinstance(n, ast.Assign)), key=lambda n: n.lineno):
        dest, value = node.targets[0], node.value
        if not (isinstance(dest, ast.Subscript) and isinstance(dest.value, ast.Name)
                and isinstance(dest.slice, ast.Constant)):
            continue
        group, key = dest.value.id, dest.slice.value
        if group == "kwargs" and isinstance(value, ast.Call) and ast.unparse(value.func) == "json.dumps":
            targets[key] = ast.unparse(value.args[0])
        elif (group != "kwargs" and isinstance(value, ast.Subscript)
              and ast.unparse(value.value) == "kwargs" and isinstance(value.slice, ast.Constant)):
            source = value.slice.value
            kind = {"boolean":"bool", "integer":"int", "float":"float"}.get(types.get(source), "str")
            wire = re.sub(r"_(.)", lambda m: m[1].upper(), key)
            parts[group].append((wire, source, kind, node in membership))
    return {key: parts[group] for key, group in targets.items() if parts[group]}


def cluster_options(fn, options):
    """Expand the public cluster arguments into their ordered request paths."""
    types = {p["name"]: p["type"] for p in options}
    fields = defaultdict(list)
    for node in sorted((n for n in operations.nodes(fn) if isinstance(n, ast.Assign)), key=lambda n: n.lineno):
        path = []
        dest = node.targets[0]
        while isinstance(dest, ast.Subscript) and isinstance(dest.slice, ast.Constant):
            path.insert(0, dest.slice.value)
            dest = dest.value
        if ast.unparse(dest) != "kwargs" or len(path) < 2:
            continue
        source = node.value
        if isinstance(source, ast.Call) and ast.unparse(source.func) == "cli_util.parse_json_parameter":
            key, kind = source.args[0].value, "json"
        else:
            if isinstance(source, ast.Subscript) and isinstance(source.slice, ast.Constant):
                key = source.slice.value
            elif isinstance(source, ast.Call) and ast.unparse(source.func) == "kwargs.get":
                key = source.args[0].value
            else:
                continue
            kind = {"integer": "int", "boolean": "bool"}.get(types.get(key), "str")
        fields[path[0]].append((".".join(path[1:]), key, kind, False))
    return fields


def generate(row):
    path = row["command"]
    object_versions = path == "os object list-object-versions"
    object_list = path == "os object list"
    object_head = path in {"os object head", "os object restore-status"}
    object_restore = path == "os object restore"
    object_copy = path == "os object copy"
    object_reencrypt = path == "os object reencrypt"
    weekly_schedule = path in {
        "data-integration schedule create-weekly-frequency",
        "data-integration schedule update-weekly-frequency",
    }
    lookup_db_home = path.startswith("db patch") and path.endswith(" by-database")
    database_list = path == "db database list"
    rover_approval = path == "rover node request-approval"
    rover_update = path == "rover node update"
    rover_secrets = path == "rover node set-secrets"
    rover_add_workload = path == "rover node add-workload"
    if database_list:
        row["operation"] = "list_databases"
        row["response"] = "list[DatabaseSummary]"
    if lookup_db_home:
        # The public Database commands first resolve databaseId to dbHomeId,
        # then call the corresponding DB home operation. Reuse that operation
        # model while retaining the public command's argument bindings.
        operation_by_command = {
            "db patch get by-database": "get_db_home_patch",
            "db patch list by-database": "list_db_home_patches",
            "db patch-history get by-database": "get_db_home_patch_history_entry",
            "db patch-history list by-database": "list_db_home_patch_history_entries",
        }
        row["operation"] = operation_by_command[path]
        response_by_command = {
            "db patch get by-database": "Patch",
            "db patch list by-database": "list[PatchSummary]",
            "db patch-history get by-database": "PatchHistoryEntry",
            "db patch-history list by-database": "list[PatchHistoryEntrySummary]",
        }
        row["response"] = response_by_command[path]
    os_package_update = path.startswith("os-management-hub ") and path.removeprefix("os-management-hub ") in {
        "dynamic-set update-packages",
        "install-all-windows-updates-in-compartment",
        "managed-instance install-windows-updates",
        "managed-instance update-packages",
        "managed-instance-group install-windows-updates",
        "managed-instance-group update-all-packages",
        "update-all-packages-in-compartment",
    }
    words = path.split()
    command = cli
    for word in words:
        command = command.commands[word]
    rover_module = inspect.unwrap(command.callback).__globals__.get("rovernode_cli")
    options = [parameters.option(p) for p in command.params if p.name != "help"]
    # Capture the public command but derive wire fields from the generated
    # operation it invokes. Translate the wrapper's kwargs back to CLI names.
    nonblank, nested, files = [], {}, {}
    rename, fixed, inverted, members = {}, {}, {}, {}
    rover = re.fullmatch(r"rover (node|standalone-cluster|station-cluster) (show|delete|change-compartment|get-encryption-key|get-certificate)", path)
    if rover:
        # Both cluster commands share the same client. The public ID flags
        # omit the rover_ prefix used by the generated operations.
        resource = "node" if rover[1] == "node" else "cluster"
        operation = {"show": f"get_rover_{resource}", "delete": f"delete_rover_{resource}",
                     "get-certificate": f"get_rover_{resource}_certificate",
                     "get-encryption-key": "get_rover_node_encryption_key",
                     "change-compartment": f"change_rover_{resource}_compartment"}[rover[2]]
        module = inspect.unwrap(command.callback).__globals__[f"rover{resource}_cli"]
        command = getattr(module, operation)
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename[f"rover_{resource}_id"] = f"{resource}_id"
        nonblank.append(f"{resource}_id")
    upload = path in {"log-analytics content-import import-custom-content", "log-analytics lookup append-data",
                      "log-analytics lookup register-lookup", "log-analytics lookup update-data"}
    file_input = {
        "data-science job create-job-artifact": "job_artifact_file",
        "data-science model create-model-artifact": "model_artifact_file",
        "data-science pipeline create-step-artifact": "step_artifact",
        "support incident put-attachment": "file",
        "opsi awr-hub-objects put": "file",
        "generative-ai-sandbox sandbox-file write": "local_file",
        "log-analytics entity upload-discovery-data": "file",
        "log-analytics upload upload-log-events-file": "file",
        "log-analytics upload upload-log-file": "file",
        "artifacts generic artifact upload-by-path": "content_body",
        "data-science ml-app-implementation upload-package": "ml_app_package_file",
    }.get(path)
    certificate = rover and rover[2] == "get-certificate"
    if certificate:
        nonblank.append("output_file_path")
    image_transfer = path.startswith(("compute image import ", "compute image export "))
    if image_transfer:
        action = words[2]
        image_fields = write_fields(command, options, f"{action}_image_details")
        module = inspect.unwrap(command.callback).__globals__["compute_cli"]
        command = module.create_image if action == "import" else module.export_image
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
    function_create = path.startswith("fn function create ")
    function_route = function_create or path.startswith("fn function update ") or path == "fn function delete"
    if function_route:
        module = inspect.unwrap(command.callback).__globals__["functionsmanagement_cli"]
        command = getattr(module, words[2] + "_function")
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename["provisioned_concurrency_config"] = "provisioned_concurrency"
        if function_create:
            if path.endswith("container-function"):
                nested["source_details"] = [("sourceType", "CONTAINER_IMAGE", "literal", False),
                                            ("image", "image", "str", False), ("imageDigest", "image_digest", "str", False)]
            elif path.endswith("pbf-function"):
                nested["source_details"] = [("sourceType", "PRE_BUILT_FUNCTIONS", "literal", False),
                                            ("pbfListingId", "pbf_listing_id", "str", False)]
            else:
                source = [("sourceType", "ARCHIVE", "literal", False)]
                if "direct-archive" in words:
                    source.extend([("archiveSourceDetails.archiveSourceType", "DIRECT_ARCHIVE", "literal", False),
                                   ("archiveSourceDetails.archiveFile", "archive_file", "str", False)])
                    files["archive_file"] = "archive_file"
                else:
                    source.append(("archiveSourceDetails.archiveSourceType", "OBJECT_STORAGE_ARCHIVE", "literal", False))
                    for wire, option in [("bucketName", "bucket_name"), ("namespace", "namespace"),
                                         ("objectName", "object_name"), ("objectVersionId", "object_version_id")]:
                        source.append(("archiveSourceDetails." + wire, option, "str", False))
                if "manual-runtime-config" in words:
                    source.extend([("runtimeConfig.runtimeConfigType", "MANUAL", "literal", False),
                                   ("runtimeConfig.functionsRuntimeVersionId", "functions_runtime_version_id", "str", False)])
                else:
                    source.append(("runtimeConfig.runtimeConfigType", "FUNCTION_UPDATE", "literal", False))
                source.extend([("runtimeConfig.functionsRuntimeName", "functions_runtime_name", "str", False),
                               ("handler", "handler", "str", False)])
                nested["source_details"] = source
    if object_list:
        module = inspect.unwrap(command.callback).__globals__["objectstorage_cli"]
        command = module.list_objects
        info = classify(command)
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename["namespace_name"] = "namespace"
    if object_reencrypt or object_copy:
        module = inspect.unwrap(command.callback).__globals__["objectstorage_cli"]
        command = module.copy_object if object_copy else module.reencrypt_object
        info = classify(command)
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
    if object_head or object_restore:
        module = inspect.unwrap(command.callback).__globals__["objectstorage_cli"]
        command = module.restore_objects if object_restore else module.head_object
        info = classify(command)
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename.update(namespace_name="namespace", object_name="name")
    if rover_update:
        command = rover_module.update_rover_node
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename["rover_node_id"] = "node_id"
    if rover_secrets:
        command = rover_module.update_rover_node
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename["rover_node_id"] = "node_id"
    if rover_add_workload:
        command = rover_module.update_rover_node
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename["rover_node_id"] = "node_id"
    typed_firewall = path.startswith(("network-firewall application ", "network-firewall service ", "network-firewall decryption-profile "))
    if not (rover or rover_update or rover_approval or rover_secrets or rover_add_workload or image_transfer or function_route or object_list or object_head or object_restore or object_reencrypt or object_copy) and row["kind"] == "custom" and row["reason"]!="custom SDK call":
        targets, actions = analyze(command)
        if path.startswith("network-firewall service ") and not targets:
            fn = inspect.unwrap(command.callback)
            for call in operations.nodes(fn):
                if isinstance(call, ast.Call) and ast.unparse(call.func) == "_invoke_service_type_specific_command":
                    for ref in call.args[2:4]:
                        info = classify(delegate(fn, ref))
                        targets.append([ast.unparse(ref), *info[2:7]])
        if typed_firewall:
            assert len(targets) == 2 and targets[0][1:] == targets[1][1:]
            targets = targets[:1]
        if len(targets) != 1 or set(actions) - {"invoke", "pop", "parse_json_parameter", "read"}:
            return "callback"
        ref, *metadata = targets[0]
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), metadata)))
        fn = inspect.unwrap(command.callback)
        nested = nested_fields(fn, options)
        if path.startswith("ce "):
            nested.update(cluster_options(fn, options))
        elif path in {"goldengate deployment create", "goldengate deployment update"}:
            # These objects are assembled from kwargs.get() and Click file inputs.
            credentials = [("adminUsername", "admin_username"), ("passwordSecretId", "password_secret_id"),
                           ("adminPassword", "admin_password"), ("identityDomainId", "identity_domain_id")]
            if path.endswith(" create"):
                credentials[:0] = [("deploymentName", "deployment_name"), ("credentialStore", "credential_store")]
            nested["ogg_data"] = [(key, source, "str", False) for key, source in credentials]
            nested["ogg_data"].extend([("certificate", "certificate_file", "file", False),
                                       ("key", "private_key_file", "file", False),
                                       ("oggVersion", "ogg_version", "str", False)])
            nested["maintenance_window"] = [("day", "maintenance_window_day", "str", False),
                                            ("startHour", "maintenance_window_start_hour", "str", False)]
        elif path == "mysql channel create-from-mysql":
            nested["target"].insert(3, ("filters", "target_filters", "json", False))
            nested["target"].append(("targetType", "DBSYSTEM", "literal", False))
        for node in operations.nodes(fn):
            if isinstance(node, ast.Call):
                target = ast.unparse(node.func)
                if target == "swap_nsg_id_value":
                    rename["network_security_group_id"] = "nsg_id"
                    nonblank.append("nsg_id")
                if target == "click.UsageError" and node.args and isinstance(node.args[0], ast.Constant):
                    match = re.fullmatch("Parameter --([a-z0-9-]+) cannot be whitespace or empty string", node.args[0].value)
                    if match:
                        nonblank.append(match[1].replace("-", "_"))
            if not isinstance(node, ast.Assign):
                continue
            dest = node.targets[0]
            if not (isinstance(dest, ast.Subscript) and isinstance(dest.slice, ast.Constant)
                    and ast.unparse(dest.value) == "kwargs"):
                continue
            key, value = dest.slice.value, node.value
            if isinstance(value, ast.Subscript) and isinstance(value.slice, ast.Constant):
                if path.startswith("network-firewall ") and isinstance(value.value, ast.Name) and value.value.id.endswith("_details"):
                    members[key] = (value.value.id, value.slice.value)
                else:
                    rename[key] = value.slice.value
            elif (isinstance(value, ast.Call) and ast.unparse(value.func) == "cli_util.parse_json_parameter"
                  and path.startswith("db key-store ")):
                rename[key] = value.args[0].value
            elif isinstance(value, ast.Constant) and isinstance(value.value, str):
                fixed[key] = value.value
            elif isinstance(value, ast.Name):
                rename[key] = value.id
            elif (isinstance(value, ast.Call) and ast.unparse(value.func) == "kwargs.pop"
                  and value.args and isinstance(value.args[0], ast.Constant)):
                rename[key] = value.args[0].value
            elif (isinstance(value, ast.UnaryOp) and isinstance(value.op, ast.Not)
                  and isinstance(value.operand, ast.Subscript) and isinstance(value.operand.slice, ast.Constant)):
                inverted[key] = value.operand.slice.value
        if "read" in actions:
            for param in options:
                name = param["name"]
                if param["type"] == "filename" and name.endswith("_file"):
                    source = name.removesuffix("_file")
                    if name == "sshkey_file":
                        source = "ssh_key"
                    if name == "ssh_public_key_file":
                        source = "key_details" if path.startswith("bastion ") else "public_key"
                    files[source] = name
        command = delegate(fn, ast.parse(ref, mode="eval").body)
    if path == "db backup list":
        rename["version"] = "db_version"
    if path == "resource-manager job create-import-tf-state-job":
        files["send_value"] = "tf_state_file"
    if file_input:
        files[file_input] = file_input
    elif upload:
        files["file"] = "file"
    required = [p for p in options if p.get("required")]
    if path == "db backup list":
        required.append(next(p for p in options if p["name"] == "compartment_id"))
    if path in {
        "log-analytics log-group change-compartment",
        "log-analytics log-group delete",
        "log-analytics log-group get",
        "log-analytics log-group update",
    }:
        required.extend(p for p in options if p["name"] == "log_group_id" and p not in required)
    if object_list or object_head or object_restore or object_reencrypt or object_copy:
        namespace = "namespace_name" if object_reencrypt or object_copy else "namespace"
        if not any(p["name"] == namespace for p in required):
            required.insert(0, next(p for p in options if p["name"] == namespace))
    if path == "os private-endpoint update" and not any(p["name"]=="namespace_name" for p in required):
        required.insert(0,next(p for p in options if p["name"]=="namespace_name"))
    if rover_approval:
        command = rover_module.update_rover_node
        info = classify(command)
        assert info[-1] == "direct"
        row = dict(row, **dict(zip(("spec", "client", "operation", "verb", "response"), info[2:7])))
        rename["rover_node_id"] = "node_id"
        fixed.update(lifecycle_state="ACTIVE", lifecycle_state_details="PENDING_APPROVAL")
    write = row["verb"] in ("POST", "PUT", "PATCH")
    if write:
        confirmation = any(p["name"] == "force" for p in options) and not rover_add_workload
        if any(p["type"] == "filename" and p["name"] not in files.values() for p in required) and row["response"] != "stream":
            return "file transfer"
    download = row["response"] in ("stream", "bytes") and any(p["name"] == "file" for p in required)
    if any(p["type"] not in {"text", "integer", "float", "choice", "filename", "datetime", "boolean", "complex type"} for p in required):
        return "typed inputs"
    if row["spec"] not in CLIENT_MAP:
        load_service_dir(row["spec"])
    client = CLIENT_MAP[row["spec"]][row["client"]]
    response = row["response"]
    array = response.startswith("list[")
    model = MODULE_TO_TYPE_MAPPINGS.get(row["spec"], {}).get(response[5:-1] if array else response)
    if not model and not download and response not in ("dict(str, object)", "str", "Empty"):
        return "unmapped model"
    op = operations.operation(client, row["operation"])
    if weekly_schedule or os_package_update or path == "os-management-hub managed-instance summarize-analytics":
        op.update(render_response_headers=True, stdout_errors=True)
    if lookup_db_home:
        op.update(lookup_db_home=True, render_response_headers=True, stdout_errors=True)
    if database_list:
        op["database_list"] = True
    if op["domain"] not in {"csaap-e.oracle.com", "idcs-guid.identity.oraclecloud.com"} and not re.fullmatch(r"[a-z0-9.-]+\.\{region\}\.(?:oc[ips]\.)?\{domain\}", op["domain"]):
        return "dynamic endpoint"
    if write and confirmation:
        tests = []
        for node in operations.nodes(inspect.unwrap(command.callback)):
            if not isinstance(node, ast.If) or not isinstance(node.test, (ast.Name, ast.BoolOp)):
                continue
            for call in ast.walk(node):
                if isinstance(call, ast.Call) and ast.unparse(call.func) == "click.confirm":
                    tests.append(([t.id for t in ast.walk(node.test) if isinstance(t, ast.Name)],ast.literal_eval(call.args[0])))
        if not tests:
            return "custom confirmation"
        op["confirmation"] = tests
    if write:
        inner = [parameters.option(p) for p in command.params if p.name != "help"]
        if object_copy:
            nonblank.extend(["namespace_name", "bucket_name"])
            op["headers"].append(("opc-sse-kms-key-id", "opc_sse_kms_key_id"))
            op["body"] = write_fields(command, inner)
        elif object_reencrypt:
            nonblank.extend(["namespace_name", "bucket_name", "object_name"])
            op["body"] = [("kmsKeyId", "kms_key_id", "str"),
                          ("sseCustomerKey", "encryption_key_file", "customer_key"),
                          ("sourceSseCustomerKey", "source_encryption_key_file", "customer_key")]
        elif object_restore:
            op["body"] = [("objectName", "name", "str"), ("hours", "hours", "int"),
                          ("versionId", "version_id", "str")]
        elif image_transfer:
            if action == "export":
                op["body"] = image_fields
            else:
                op["body"] = [("compartmentId", "compartment_id", "str")]
                op["body"].extend(("imageSourceDetails." + wire, arg, kind) for wire, arg, kind in image_fields)
                op["body"].extend([("displayName", "display_name", "str"), ("definedTags", "defined_tags", "json"),
                                   ("freeformTags", "freeform_tags", "json"), ("launchMode", "launch_mode", "str")])
        elif path.startswith("db data-guard-association create "):
            op["body"] = write_fields(command, inner, "details")
            nested["data_collection_options"] = [
                ("isDiagnosticsEventsEnabled", "is_diagnostics_events_enabled", "bool", False),
                ("isHealthMonitoringEnabled", "is_health_monitoring_enabled", "bool", False),
                ("isIncidentLogsEnabled", "is_incident_logs_enabled", "bool", False)]
        elif path in {"bv backup copy", "bv boot-volume-backup copy"}:
            nonblank.append("volume_backup_id" if path == "bv backup copy" else "boot_volume_backup_id")
            op["body"] = [("destinationRegion", "destination_region", "str"),
                          ("displayName", "display_name", "str"), ("kmsKeyId", "kms_key_id", "str")]
        elif path == "db system patch":
            op["headers"] = []
            op["body"] = [("version.patchId", "patch_id", "str"),
                          ("version.isOlderVersionAcknowledged", "is_older_version_acknowledged", "bool"),
                          ("version.action", "patch_action", "str")]
        elif path == "iam tag-namespace update":
            nonblank.append("tag_namespace_id")
            op["query"] = []
            op["body"] = [("description", "description", "str"), ("freeformTags", "freeform_tags", "json"),
                          ("definedTags", "defined_tags", "json")]
        elif path == "generative-ai-data enrichment-jobs cancel":
            rename["enrichment_job_id"] = "job_id"
            nonblank.extend(["semantic_store_id","job_id"])
            op["body"] = []
            op["no_payload"] = True
        elif path == "iam group add-user":
            op["body"] = [("userId", "user_id", "str"), ("groupId", "group_id", "str")]
        elif rover_approval:
            op["body"] = [("lifecycleState", "lifecycle_state", "str"),
                          ("lifecycleStateDetails", "lifecycle_state_details", "str")]
            op["pre_request_stdout"] = "Changing the state of the rover node to PENDING_APPROVAL"
        elif rover_update:
            op["body"] = write_fields(command, inner)
            op["defaults"] = [("lifecycle_state_details", "PENDING_SUBMISSION")]
            op["pre_request_stdout_if_empty"] = [
                "lifecycle_state_details",
                "WARNING:Rover node will be updated with lifecycle state details PENDING_SUBMISSION",
            ]
        elif rover_add_workload:
            op["body"] = [("nodeWorkloads", "node_workloads", "json")]
            op["lookup_rover_node"] = True
        elif rover_secrets:
            op["body"] = [("superUserPassword", "super_user_password", "str"),
                          ("unlockPassphrase", "unlock_passphrase", "str")]
        elif re.fullmatch(r"iam tag(-namespace)? (retire|reactivate)", path):
            fixed["is_retired"] = str(path.endswith(" retire")).lower()
            op["body"] = [("isRetired", "is_retired", "bool")]
            if words[1] == "tag":
                nonblank.extend(["tag_namespace_id", "tag_name"])
        elif file_input or upload:
            op["upload"] = file_input or "file"
            if file_input:
                if path != "opsi awr-hub-objects put":
                    op["headers"].append(("content-type", "upload_content_type"))
                    op.setdefault("fixed", []).append(("upload_content_type", "application/octet-stream"))
                op["file_only"] = path.startswith(("log-analytics ", "artifacts ")) or path.endswith("-artifact")
                if path == "support incident put-attachment":
                    rename["attachment_name"] = "file"
                if path == "opsi awr-hub-objects put":
                    rename["object_name"] = "file"
            op["body"] = []
        else:
            op["body"] = write_fields(command, inner)
        if op["body"] is None:
            return "complex request"
    if not op["path"].startswith("/"):
        return "dynamic path"
    if rename:
        for key in ("path_params", "query", "headers"):
            op[key] = [(wire, rename.get(name, name)) for wire, name in op[key]]
        op["body"] = [(wire, name if kind == "literal" else rename.get(name, name), kind)
                      for wire, name, kind in op["body"]]
        if "confirmation" in op:
            op["confirmation"] = [([rename.get(n, n) for n in names], msg)
                                  for names, msg in op["confirmation"]]
    if path in {"ce cluster create", "ce node-pool create", "ce node-pool update"}:
        pairs = re.findall(r"Cannot specify --([a-z-]+) without --([a-z-]+)", inspect.getsource(fn))
        op["requires"] = [(a.replace("-", "_"), b.replace("-", "_")) for a, b in pairs]
    if object_versions:
        nonblank.extend(["namespace_name", "bucket_name"])
    if nonblank:
        op["nonblank"] = nonblank
    if fixed:
        op["fixed"] = sorted(fixed.items())
    if row["kind"] == "custom" and write:
        # A wrapper may make a required parameter optional. Bare assignments
        # in the generated callback still serialize its missing value as null.
        root = next(n for n in operations.nodes(inspect.unwrap(command.callback)) if isinstance(n, ast.FunctionDef))
        unconditional = {ast.unparse(node.targets[0]) for node in root.body if isinstance(node, ast.Assign)}
        optional = {p["name"] for p in options if not p.get("required")}
        public = {p["name"]: p["type"] for p in options}
        json_options = {p["name"] for p in options if p["type"] == "complex type" and not p.get("multiple")}
        callback_names = {name: original for original, name in rename.items()}
        bindings, nullable = [], []
        for wire, source, kind in op["body"]:
            target = "_details" + "".join(f"[{name!r}]" for name in wire.split("."))
            if typed_firewall and wire == "type" and path != "network-firewall application create":
                source, kind = "type", "str"
            if source in members:
                source, member = members[source]
                assert wire == member
                kind = "member_or_null" if wire == "portRanges" else "member"
            if path == "database-migration connection create-oracle-connection" and source == "wallet":
                kind = "wallet"
            if source in files:
                if (path, source) in {("iam user api-key upload", "key"),
                                      ("database-migration connection create-oracle-connection", "ssh_key")}:
                    bindings.append((wire, source, "str"))
                    bindings.append((wire, files[source], "file"))
                    continue
                if source == "key_details":
                    wire += ".publicKeyContent"
                source, kind = files[source], "file"
                if source == "tf_state_file":
                    kind = "tf_state"
            if source in nested:
                if source == "ogg_data" or (path.startswith("ce ") and source in {"node_config_details", "options"}):
                    bindings.append((wire, "", "object"))
                for key, arg, typ, include_null in nested[source]:
                    member = wire + "." + key
                    bindings.append((member, arg, typ))
                    if include_null:
                        nullable.append(member)
                continue
            if source == "user_password" and "user_password_secret_id" in public:
                source, kind = "user_password_secret_id", "secret"
            if source in inverted:
                source, kind = inverted[source], "inverted"
            elif kind in ("int", "float", "bool") and public.get(source) == "text":
                kind = "str"
            elif kind == "strings" and source in json_options:
                kind = "json"
                if source in callback_names:
                    op.setdefault("json_parameter_names", {})[source] = callback_names[source]
            if target in unconditional and (source in optional or source not in public and source not in fixed) and kind not in ("literal", "object", "inverted"):
                nullable.append(wire)
            bindings.append((wire, source, kind))
        if nullable:
            op["nullable"] = nullable
        op["body"] = bindings
    names = {p["name"] for p in required if p["name"] != "file"}
    if lookup_db_home:
        names.discard("database_id")
        names.add("db_home_id")
    if path.startswith("model-deployment inference-result "):
        op["payload"] = ["request_body", True]
        op["nonblank"] = ["model_deployment_id"]
        names.discard("request_body")
    if path == "apm-config data-file put":
        op["payload"] = ["data_file_body", False]
        names.discard("data_file_body")
    if file_input and path not in {"support incident put-attachment", "opsi awr-hub-objects put"}:
        names.discard(file_input)
    if path in {"support incident put-attachment", "opsi awr-hub-objects put"}:
        names.add("file")
    if certificate:
        names.discard("output_file_path")
    names -= {source for _, source, _ in op["body"]} - {source for _,source in op["path_params"]}
    names -= {p["name"] for p in required if any(kind=="literal" and wire.lower() == p["name"].replace("_","").lower() for wire, _,kind in op["body"])}
    if not {name for _, name in op["path_params"]} <= names or not names <= {name for _, name in op["path_params"] + op["query"] + op["headers"]}:
        aliases = {arg.arg: arg.value.id
                   for call in operations.nodes(inspect.unwrap(command.callback))
                   if isinstance(call, ast.Call) and getattr(call.func, "attr", None) == row["operation"]
                   for arg in call.keywords if isinstance(arg.value, ast.Name)}
        for field in ("path_params", "query", "headers"):
            op[field] = [(wire, rename.get(aliases.get(name, name), aliases.get(name, name))) for wire, name in op[field]]
    if not {name for _, name in op["path_params"]} <= names:
        return "path alias"
    bound = {name for _, name in op["path_params"] + op["query"] + op["headers"]}
    if write and not names <= bound:
        for node in operations.nodes(getattr(client, row["operation"])):
            if isinstance(node, ast.Assign) and ast.unparse(node.targets[0]) == "header_params" and isinstance(node.value, ast.Dict):
                for key, val in zip(node.value.keys, node.value.values):
                    if isinstance(val, ast.Name) and val.id in names - bound:
                        op["headers"].append((key.value.lower(),val.id))
                        bound.add(val.id)
            if isinstance(node, ast.keyword) and node.arg == "body" and isinstance(node.value, ast.Name):
                for param in required:
                    if param["name"] == node.value.id and param["name"] in names - bound:
                        op["payload"] = [param["name"],param["type"] == "complex type"]
                        bound.add(param["name"])
    if not names <= bound:
        if rover_add_workload:
            names -= {"type", "bucket_name", "prefix", "range_start", "range_end"}
        if not names <= bound:
            return "parameter mapping"
    # Some SDK methods replace the supplied operation_name before expanding the path.
    constants = {n.targets[0].id: n.value.value for n in operations.nodes(getattr(client, row["operation"]))
                 if isinstance(n, ast.Assign) and isinstance(n.targets[0], ast.Name)
                 and isinstance(n.value, ast.Constant) and isinstance(n.value.value, str)} if any(
                     source == "operation_name" for _,source in op["path_params"]) else {}
    for placeholder, source in op["path_params"].copy():
        if source in constants:
            op["path"] = op["path"].replace("{" + placeholder + "}", constants[source])
            op["path_params"].remove((placeholder, source))
    wait = next((p for p in options if p["name"] == "wait_for_state"), None)
    if rover or path == "iam tag-namespace update":
        wait = None
    if (write or row["verb"] == "DELETE") and wait:
        gap = bind_waiter(command, row, client, op, rename)
        if gap:
            return gap
    elif wait:
        if hasattr(client, "get_work_request"):
            return "work request waiter"
        op["unavailable_waiter"] = True
    if download:
        op.update(model=[], response="Download")
        body = b"\x00example\xff\n"
    elif response in ("dict(str, object)", "str", "Empty"):
        op["response"] = {"dict(str, object)": "Json", "str": "str", "Empty": "Empty"}[response]
        body = {"exampleKey": "example"} if response == "dict(str, object)" else "example"
        expected = body
    else:
        types = MODULE_TO_TYPE_MAPPINGS[row["spec"]]
        op["model"] = fields(model)
        op["response"] = "Model"
        item_key = "objects" if object_list else "items"
        items = next((kind[5:-1] for wire, _, kind in op["model"]
                      if wire == item_key and kind.startswith("list[")), None)
        collection = not array and not row["operation"].startswith("get_") and items in types
        root = model
        if collection:
            model = types[items]
            op["items"] = fields(model)
            op["response"] = "Collection"
            if object_list:
                op["model"] = [(wire, "items" if wire == item_key else field, kind)
                               for wire, field, kind in op["model"]]
        op.update(variants(model, types))
        if model.__name__ == "DatabaseToolsDatabaseApiGatewayConfigGlobal":
            op["enums"] = {"type": [model.TYPE_DEFAULT]}
        choice = next(iter(op.get("variants", {})), None)
        selected = op["variants"][choice] if choice else op.get("items", op["model"])
        body = {wire: "example" for wire, _, kind in selected if kind == "str" and wire in ("id", "name", "displayName")}
        if model.__name__ == "MigrationPhaseSummary":
            body["name"] = model.NAME_ODMS_CLEANUP
        if model.__name__ == "SoftwareSourceVendorSummary":
            body["name"] = model.NAME_ORACLE
        if model.__name__ == "ManagedInstanceAnalyticSummary":
            body["name"] = model.NAME_TOTAL_INSTANCE_COUNT
            op["enums"] = {"name": sorted(value for key, value in inspect.getmembers(model) if key.startswith("NAME_"))}
        if choice:
            body[op["discriminator"]] = choice
        expected = {field: body.get(wire) for wire, field, _ in selected}
        if array:
            op["response"] = "Array"
            body, expected = [body], [expected]
        elif collection:
            body = {item_key: [body]}
            expected = {field: [expected] if wire == item_key else None for wire, field, _ in op["model"]}
        if op["response"] in ("Array", "Collection") and any(p["name"] == "all_pages" for p in options):
            op["paginate"] = True
        if collection and "awr-result-type" in expected and hasattr(root, "get_subtype"):
            for node in operations.nodes(root.get_subtype):
                if isinstance(node, ast.Compare) and isinstance(node.comparators[0], ast.Constant):
                    kind = node.comparators[0].value
                    if root.get_subtype({"awrResultType": kind}) == root.__name__:
                        body["awrResultType"] = kind
                        instance = root()
                        instance.awr_result_type = kind
                        expected["awr-result-type"] = instance.awr_result_type
                        if instance.awr_result_type != kind:
                            op["enums"] = {"awrResultType": sorted(
                                value for name, value in inspect.getmembers(root)
                                if name.startswith("AWR_RESULT_TYPE_"))}
                        break
    argv = words.copy()
    if path == "os private-endpoint update":
        required.append(next(p for p in options if p["name"]=="name"))
        required.append(next(p for p in options if p["name"]=="namespace"))
    if write and not any(p["name"] in {source for _,source,_ in op["body"]} for p in required):
        extra = next((p for p in options if p["name"] == "display_name" and p["type"] == "text"), None)
        if extra:
            required.append(extra)
    for param in options:
        if param["name"] in files.values() and param not in required:
            required.append(param)
    if path == "goldengate deployment create":
        required.extend(p for p in options if p["name"] in ("deployment_name", "admin_username", "password_secret_id") and p not in required)
    if typed_firewall:
        required.extend(p for p in options if p["name"] == "type" and p not in required)
    if path == "vault secret create-base64":
        required.extend(p for p in options if p["name"] == "secret_content_content" and p not in required)
    if object_head:
        op["response"] = "ObjectHead" if path == "os object head" else "ObjectRestoreStatus"
    inputs = {}
    for n, p in enumerate(required):
        value = {"datetime":"2020-01-01T11:12:13Z", "boolean":"true", "filename": "-", "integer": "12", "float": "1.5"}.get(p["type"], f"example{n}")
        if any(source == p["name"] and kind == "json" for _, source, kind in op["body"]):
            value = "{}"
        if p["type"] == "complex type":
            value = "{}"
        if p["type"] == "choice":
            value = p["choices"][0]
        if path == "database-migration connection create-oracle-connection" and p["name"] == "technology_type":
            value = "ORACLE_DATABASE"
        if p["name"] == "destination_region":
            value = "us-ashburn-1"
        if path.startswith("model-deployment inference-result ") and p["name"] == "request_body":
            value = '{"feature_one": 1, "feature-two": "example"}'
        if p["name"] == "secret_content_content":
            value = "ZXhhbXBsZQ=="
        if p["name"] == "connection_ips":
            value = '["192.0.2.1"]'
        if members and p["name"] == "source":
            value = "OCI_VAULT"
        if not typed_firewall and p["name"] in {src for src, _ in members.values()}:
            value = json.dumps(dict(name="example", condition={}, action="INSPECT", description="sample",
                                    profile={}, position={}, protocol="VXLAN", source="OCI_VAULT",
                                    type="SSL_INBOUND_INSPECTION", vaultSecretId="example", versionNumber=2))
        if typed_firewall:
            discriminator = {"application":"ICMP", "service":"TCP_SERVICE", "decryption-profile":"SSL_FORWARD_PROXY"}[words[1]]
            if p["name"] == "type":
                value = discriminator
            if p["name"].endswith("_details"):
                value = json.dumps(dict(name="example", type=discriminator, icmpType=8, icmpCode=0,
                                        portRanges=[{"minimumPort":42,"maximumPort":43}],
                                        isExpiredCertificateBlocked=False,isUnsupportedVersionBlocked=True))
                if path == "network-firewall service update":
                    value = json.dumps({"type": discriminator})
        if p["name"] in files.values():
            value = "fixture-" + p["name"] + (".zip" if p["name"] == "archive_file" else "")
            inputs[value] = f"example {p['name']}\nsecond line\n"
        argv.extend([p["flags"][0], value])
    if rover_add_workload:
        argv.extend(["--bucket-name", "example-bucket", "--prefix", "sample-",
                     "--range-start", "a", "--range-end", "z", "--force"])
    for _, source, kind in op["body"]:
        if kind != "strings":
            continue
        param = next(p for p in options if p["name"] == source)
        values = param.get("choices") or ["first", "second"]
        for value in values[:2]:
            argv.extend([param["flags"][0], value])
    for wire, source in op["query"]:
        if wire not in op.get("repeated", []):
            continue
        param = next((p for p in options if p["name"] == source), None)
        if param and param.get("multiple") and len(param.get("choices", [])) >= 2:
            for value in param["choices"][:2]:
                argv.extend([param["flags"][0], value])
    poll_example = path in {"adm remediation-run cancel", "adm knowledge-base change-compartment",
                           "bv backup copy", "bv boot-volume-backup copy", "generative-ai-data enrichment-jobs cancel"}
    if wait and (not write or poll_example) and not op.get("work_error"):
        argv.extend(["--wait-for-state", wait["choices"][0]])
    if path in {"compute instance list", "network vcn list", "compute compute-cluster list"}:
        argv.append("--all")
        rows = expected if array else expected["items"]
        rows.append(dict(rows[0], id="second"))
    if row["verb"] == "DELETE" or (write and confirmation):
        argv.append("--force")
    if path == "os object head":
        argv.extend(["--query", "{etag:etag}"])
    if object_copy:
        argv.extend(["--destination-namespace", "target", "--destination-region", "us-phoenix-1"])
    if os_package_update:
        flag = next(p["flags"][0] for p in options if p["name"] in {"update_types", "windows_update_types"})
        argv.extend([flag, '["SECURITY","BUGFIX"]'])
    if weekly_schedule:
        argv.extend(["--days", '["MONDAY","FRIDAY"]'])
    if certificate:
        with tempfile.TemporaryDirectory() as folder:
            index = argv.index("--output-file-path") + 1
            argv[index] = "certificate.pem"
            output = Path(folder) / argv[index]
            expanded = argv.copy()
            expanded[index] = str(output)
            case = capture(expanded, {"certificate": "synthetic certificate\n"}, op)
            if case:
                case.update(argv=argv, outputs={argv[index]: output.read_text()})
    elif inputs:
        with tempfile.TemporaryDirectory() as folder:
            for name, content in inputs.items():
                (Path(folder) / name).write_bytes(content.encode())
            expanded = [str(Path(folder) / arg) if arg in inputs else arg for arg in argv]
            case = capture(expanded, body, op)
            if case:
                case.update(argv=argv, files=inputs)
    else:
        input_text = "parity-secret-one\nparity-secret-one\nparity-secret-two\nparity-secret-two\n" if rover_secrets else None
        case = capture(argv, body, op, accepted=os_package_update, lookup_db_home=lookup_db_home,
                       database_list=database_list, lookup_rover_node=rover_add_workload,
                       input_text=input_text)
    if case is None:
        return "reference callback"
    if rover_secrets:
        case["stdin"] = input_text
    if write and not op.get("payload") and not (upload or file_input):
        request_body = (
            case["request"]["pages"][0]["body"]
            if rover_add_workload else case["request"].get("body", "")
        )
        payload = json.loads(request_body or "{}")
        if not op["body"] and not op.get("no_payload"):
            op["empty_object"] = True
        if not set(payload) <= {wire.split(".")[0] for wire, _, _ in op["body"]}:
            return "implicit body field"
    case["id"] = "generated-" + "-".join(words)
    if os_package_update and json.loads(case["stdout"] or "{}") == {"opc-work-request-id": "work-example"}:
        return op, case
    if path == "os object restore-status" and case["stderr"] == "Available, this object is available for download.\n":
        return op, case
    if row["verb"] == "HEAD" and json.loads(case["stdout"]) == {"etag": "example-etag"}:
        return op, case
    if poll_example or (not write and "work_poll" in op):
        return op, case
    if certificate or download or (response == "Empty" and not case["stdout"]):
        return op, case
    envelope = {"data": expected["items"], "prefixes": []} if object_list or object_versions else {"data": expected}
    rendered = case["stdout"].split("\n", 1)[1] if rover_approval or rover_update else case["stdout"]
    if rover_secrets:
        rendered = rendered[rendered.find("{"):]
    if json.loads(rendered) != envelope:
        return "response conversion"
    return op, case


def batch(entry):
    service, rows = entry
    load_service(service)
    # Click reports duplicate wrapper options once per Python process. These
    # warnings expose the local installation path and depend on capture order.
    warnings.filterwarnings("ignore", message=r"The parameter .* is used more than once\.",
                            category=UserWarning, module=r"click\.core")
    output = {}
    for row in rows:
        try:
            result = generate(row)
        except (StopIteration, KeyError, TypeError, IndexError, AttributeError, ValueError, AssertionError) as error:
            result = "extractor " + type(error).__name__
        output[row["command"]] = result
    return output


def eligible(row, custom):
    """Whether the generator attempts this inventory row.

    Manual ``operations.ENABLED`` routes, custom callbacks outside
    ``data/custom-routes.txt`` and generated rows without a supported
    verb are never attempted; candidate staging reports them as
    manual or unsupported instead of silently skipping them.
    """
    if row["command"] in operations.ENABLED:
        return False
    if row["kind"] == "custom" and row["command"] not in custom:
        return False
    if row["kind"] == "generated" and row["verb"] not in ("GET", "HEAD", "DELETE", "POST", "PUT", "PATCH"):
        return False
    return True


def main():
    require_reference_or_exit()
    tasks = defaultdict(list)
    custom = set((ROOT / "data/custom-routes.txt").read_text().splitlines())
    previous = ROOT / "target/generated.json"
    results = json.loads(previous.read_text()) if previous.exists() and len(sys.argv) > 1 else {}
    with (ROOT / "data/inventory.tsv").open() as file:
        for row in csv.DictReader(file, delimiter="\t"):
            if not eligible(row, custom):
                continue
            service = row["command"].split()[0]
            if len(sys.argv) == 1 or service in sys.argv[1:]:
                tasks[service].append(row)
    with tempfile.TemporaryDirectory() as tmp:
        setup(Path(tmp))
        os.environ["OCI_PYSDK_PROPAGATION_REQUEST_ID_FILE"] = str(Path(tmp) / "request-id")
        with mp.get_context("fork").Pool(3, maxtasksperchild=1) as pool:
            results.update({k:v for group in pool.imap_unordered(batch,tasks.items()) for k,v in group.items()})
    requested = {row["command"] for rows in tasks.values() for row in rows}
    assert requested <= results.keys()
    print(Counter(value if isinstance(value,str) else "captured" for value in results.values()))
    (ROOT / "target/generated.json").write_text(json.dumps(dict(sorted(results.items()))))


if __name__ == "__main__":
    main()
