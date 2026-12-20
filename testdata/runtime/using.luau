-- Lune spec for RuntimeLib's dispose protocol (`TS.using`, `TS.usingBlock`).
-- Run: lune run testdata/runtime/using.luau include
-- Ports the runtime cases of TypeScript's usingDeclarations.ts and awaitUsingDeclarations.ts
-- (src/testRunner/unittests/evaluation, branch release-6.0) and test262's
-- test/staging/explicit-resource-management/.

local fs = require("@lune/fs")
local luau = require("@lune/luau")
local process = require("@lune/process")
local roblox = require("@lune/roblox")
local task = require("@lune/task")

local includeDir = process.args[1] or "include"

local game = roblox.Instance.new("DataModel")
roblox.implementProperty("RunService", "Heartbeat", function()
	return {}
end, function() end)

local function isFakeConnection(value)
	return type(value) == "table" and rawget(value, "__fakeConnection") == true
end

local function fakeTypeof(value)
	if isFakeConnection(value) then
		return "RBXScriptConnection"
	end
	return typeof(value)
end

local function load(name, env)
	local source = fs.readFile(`{includeDir}/{name}.lua`)
	return luau.load(luau.compile(source), {
		debugName = name,
		environment = env,
	})()
end

local function environment(extra)
	local env = { game = game, task = task, typeof = fakeTypeof }
	for key, value in roblox do
		env[key] = value
	end
	for key, value in extra do
		env[key] = value
	end
	return env
end

local Promise = load("Promise", environment({}))
local TS = load(
	"RuntimeLib",
	environment({
		script = { Parent = { Promise = "Promise" } },
		require = function()
			return Promise
		end,
	})
)

local failures = 0
local function test(name, fn)
	local ok, err = pcall(fn)
	if ok then
		print(`ok   {name}`)
	else
		failures += 1
		print(`FAIL {name}: {err}`)
	end
end

local function eq(actual, expected, what)
	if actual ~= expected then
		error(`{what or "value"}: expected {tostring(expected)}, got {tostring(actual)}`, 2)
	end
end

local function eqList(actual, expected)
	eq(table.concat(actual, ","), table.concat(expected, ","), "log")
end

local function disposable(log, name, throws)
	return {
		[TS.Symbol_dispose] = function(self)
			table.insert(log, name)
			if throws then
				error(throws)
			end
		end,
	}
end

local function isSuppressed(value)
	return type(value) == "table" and getmetatable(value) == TS.SuppressedError
end

test("symbols are distinct and printable", function()
	assert(TS.Symbol_dispose ~= TS.Symbol_asyncDispose)
	eq(tostring(TS.Symbol_dispose), "Symbol(Symbol.dispose)")
	eq(tostring(TS.Symbol_asyncDispose), "Symbol(Symbol.asyncDispose)")
end)

test("using returns the value", function()
	local log = {}
	local d = disposable(log, "a")
	TS.usingBlock(function(stack)
		eq(TS.using(stack, d, false), d)
	end)
end)

test("disposes after the body, in reverse order", function()
	local log = {}
	TS.usingBlock(function(stack)
		TS.using(stack, disposable(log, "1"), false)
		TS.using(stack, disposable(log, "2"), false)
		table.insert(log, "body")
	end)
	table.insert(log, "after")
	eqList(log, { "body", "2", "1", "after" })
end)

test("self is the value", function()
	local d
	local seen
	d = {
		[TS.Symbol_dispose] = function(self)
			seen = self
		end,
	}
	TS.usingBlock(function(stack)
		TS.using(stack, d, false)
	end)
	eq(seen, d, "self")
end)

test("body error propagates after disposal", function()
	local log = {}
	local bodyError = { "body" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1"), false)
		error(bodyError)
	end)
	eq(ok, false)
	eq(err, bodyError, "error")
	eqList(log, { "1" })
end)

test("one dispose error propagates as is", function()
	local log = {}
	local disposeError = { "dispose" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1", disposeError), false)
	end)
	eq(ok, false)
	eq(err, disposeError, "error")
end)

test("a string body error propagates unchanged", function()
	local ok, err = pcall(TS.usingBlock, function()
		error("boom", 0)
	end)
	eq(ok, false)
	eq(err, "boom", "error")
end)

test("a string dispose error propagates unchanged", function()
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, {
			[TS.Symbol_dispose] = function()
				error("boom", 0)
			end,
		}, false)
	end)
	eq(ok, false)
	eq(err, "boom", "error")
end)

test("disposal continues after a throwing dispose", function()
	local log = {}
	local disposeError = { "dispose" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1"), false)
		TS.using(stack, disposable(log, "2", disposeError), false)
	end)
	eq(ok, false)
	eq(err, disposeError, "error")
	eqList(log, { "2", "1" })
end)

test("body error and dispose error make a SuppressedError", function()
	local log = {}
	local bodyError, disposeError = { "body" }, { "dispose" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1", disposeError), false)
		error(bodyError)
	end)
	eq(ok, false)
	assert(isSuppressed(err), "SuppressedError")
	eq(err.error, disposeError, "error")
	eq(err.suppressed, bodyError, "suppressed")
	eq(err.message, "An error was suppressed during disposal.", "message")
	assert(string.find(tostring(err), "SuppressedError", 1, true), "tostring")
end)

test("two dispose errors make a SuppressedError", function()
	local log = {}
	local error1, error2 = { "1" }, { "2" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1", error1), false)
		TS.using(stack, disposable(log, "2", error2), false)
	end)
	eq(ok, false)
	eqList(log, { "2", "1" })
	assert(isSuppressed(err), "SuppressedError")
	eq(err.error, error1, "error")
	eq(err.suppressed, error2, "suppressed")
end)

test("body error and two dispose errors nest", function()
	local log = {}
	local bodyError, error1, error2 = { "body" }, { "1" }, { "2" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1", error1), false)
		TS.using(stack, disposable(log, "2", error2), false)
		error(bodyError)
	end)
	eq(ok, false)
	assert(isSuppressed(err), "outer SuppressedError")
	eq(err.error, error1, "outer error")
	assert(isSuppressed(err.suppressed), "inner SuppressedError")
	eq(err.suppressed.error, error2, "inner error")
	eq(err.suppressed.suppressed, bodyError, "inner suppressed")
end)

test("error(nil) in the body counts as an error", function()
	local log = {}
	local disposeError = { "dispose" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1", disposeError), false)
		error(nil)
	end)
	eq(ok, false)
	assert(isSuppressed(err), "SuppressedError")
	eq(err.error, disposeError, "error")
	eq(err.suppressed, nil, "suppressed")
end)

test("error(nil) in the body propagates without dispose errors", function()
	local log = {}
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1"), false)
		error(nil)
	end)
	eq(ok, false)
	eq(err, nil, "error")
	eqList(log, { "1" })
end)

test("the dispose method is read once, at registration", function()
	local log = {}
	local d = disposable(log, "original")
	TS.usingBlock(function(stack)
		TS.using(stack, d, false)
		d[TS.Symbol_dispose] = function()
			table.insert(log, "replaced")
		end
	end)
	eqList(log, { "original" })
end)

test("a non-disposable value throws at registration; earlier entries dispose", function()
	local log = {}
	local ok = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1"), false)
		TS.using(stack, {}, false)
		table.insert(log, "body")
	end)
	eq(ok, false)
	eqList(log, { "1" })
end)

test("a non-callable dispose method throws at registration", function()
	local log = {}
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, { [TS.Symbol_dispose] = 5 }, false)
		table.insert(log, "body")
	end)
	eq(ok, false)
	eq(string.find(err, "Object is not disposable", 1, true) ~= nil, true, "message")
	eqList(log, {})
end)

test("a callable table is a dispose method", function()
	local log = {}
	local method = setmetatable({}, {
		__call = function()
			table.insert(log, "called")
		end,
	})
	TS.usingBlock(function(stack)
		TS.using(stack, { [TS.Symbol_dispose] = method }, false)
	end)
	eqList(log, { "called" })
end)

test("nil is skipped", function()
	local log = {}
	TS.usingBlock(function(stack)
		TS.using(stack, disposable(log, "1"), false)
		eq(TS.using(stack, nil, false), nil)
		TS.using(stack, disposable(log, "2"), false)
	end)
	eqList(log, { "2", "1" })
end)

test("exitType and returns pass through", function()
	local log = {}
	local exitType, returns = TS.usingBlock(function(stack)
		TS.using(stack, disposable(log, "1"), false)
		return TS.TRY_RETURN, { 42 }
	end)
	eq(exitType, TS.TRY_RETURN, "exitType")
	eq(returns[1], 42, "returns")
	eqList(log, { "1" })
	eq(TS.usingBlock(function()
		return TS.TRY_BREAK
	end), TS.TRY_BREAK, "break")
	eq(TS.usingBlock(function()
		return TS.TRY_CONTINUE
	end), TS.TRY_CONTINUE, "continue")
	eq(TS.usingBlock(function() end), nil, "fallthrough")
end)

test("a dispose error wins over a control-flow exit", function()
	local log = {}
	local disposeError = { "dispose" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, disposable(log, "1", disposeError), false)
		return TS.TRY_RETURN, { 1 }
	end)
	eq(ok, false)
	eq(err, disposeError, "error")
end)

test("async prefers asyncDispose", function()
	local log = {}
	local d = {
		[TS.Symbol_asyncDispose] = function()
			table.insert(log, "async")
		end,
		[TS.Symbol_dispose] = function()
			table.insert(log, "sync")
		end,
	}
	TS.usingBlock(function(stack)
		TS.using(stack, d, true)
	end)
	eqList(log, { "async" })
end)

test("sync using ignores asyncDispose", function()
	local ok = pcall(TS.usingBlock, function(stack)
		TS.using(stack, {
			[TS.Symbol_asyncDispose] = function() end,
		}, false)
	end)
	eq(ok, false)
end)

test("async falls back to dispose and does not await its result", function()
	local log = {}
	local pending = Promise.new(function() end)
	TS.usingBlock(function(stack)
		TS.using(stack, {
			[TS.Symbol_dispose] = function()
				table.insert(log, "sync")
				return pending
			end,
		}, true)
	end)
	table.insert(log, "after")
	eqList(log, { "sync", "after" })
end)

test("asyncDispose result is awaited", function()
	local log = {}
	TS.usingBlock(function(stack)
		TS.using(stack, {
			[TS.Symbol_asyncDispose] = function()
				return Promise.new(function(resolve)
					task.delay(0, function()
						table.insert(log, "resolved")
						resolve()
					end)
				end)
			end,
		}, true)
	end)
	table.insert(log, "after")
	eqList(log, { "resolved", "after" })
end)

test("a rejected asyncDispose propagates its reason", function()
	local reason = { "rejected" }
	local ok, err = pcall(TS.usingBlock, function(stack)
		TS.using(stack, {
			[TS.Symbol_asyncDispose] = function()
				return Promise.reject(reason)
			end,
		}, true)
	end)
	eq(ok, false)
	eq(err, reason, "error")
end)

test("Instance disposes with Destroy", function()
	local folder = roblox.Instance.new("Folder")
	local part = roblox.Instance.new("Part")
	part.Parent = folder
	TS.usingBlock(function(stack)
		eq(TS.using(stack, part, false), part)
	end)
	eq(part.Parent, nil, "Parent")
	eq(#folder:GetChildren(), 0, "children")
end)

test("Instance disposes with Destroy under await using", function()
	local folder = roblox.Instance.new("Folder")
	local part = roblox.Instance.new("Part")
	part.Parent = folder
	TS.usingBlock(function(stack)
		TS.using(stack, part, true)
	end)
	eq(part.Parent, nil, "Parent")
end)

test("RBXScriptConnection disposes with Disconnect", function()
	local log = {}
	local connection = {
		__fakeConnection = true,
		Disconnect = function(self)
			table.insert(log, if isFakeConnection(self) then "disconnected" else "bad self")
		end,
	}
	TS.usingBlock(function(stack)
		TS.using(stack, connection, false)
	end)
	eqList(log, { "disconnected" })
end)

if failures > 0 then
	print(`{failures} failed`)
	process.exit(1)
end
print("all passed")
