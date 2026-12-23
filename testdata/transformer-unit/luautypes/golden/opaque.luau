-- Compiled with sloptor v3.0.3
type defined = unknown
type function __Omit(T: type, K: type)
	local function method(value: type, class: type): type
		if value:is("intersection") then
			local parts = {}
			for _, item in value:components() do
				table.insert(parts, (method(item, class)))
			end
			return types.intersectionof(table.unpack(parts))
		end
		if not value:is("function") then
			return value
		end
		local readable, parameters = pcall(function()
			return value:parameters()
		end)
		local result = types.copy(value)
		if readable then
			local head = parameters.head or {}
			if head[1] ~= class then
				return value
			end
			head[1] = types.any
			result:setparameters(head, parameters.tail)
			return result
		end
		local head = { types.any }
		local probe = { class }
		for _ = 1, 10 do
			if value:issubtypeof(types.newfunction({
				head = probe,
			}, {
				tail = types.unknown,
			})) then
				result:setparameters(head)
			end
			table.insert(head, types.any)
			table.insert(probe, types.never)
		end
		return result
	end
	local function members(value: type, owner: type?): type
		if not owner and not value:is("class") and not value:is("extern") then
			return value
		end
		local result = if owner then types.copy(value) else types.newtable()
		local class: type? = value
		while class do
			for key, prop in class:properties() do
				if owner or not result:readproperty(key) then
					if prop.read then
						result:setreadproperty(key, (method(prop.read, owner or class)))
					end
					if prop.write then
						result:setwriteproperty(key, (method(prop.write, owner or class)))
					end
				end
			end
			class = if owner then nil else class:readparent()
		end
		return result
	end
	if T:is("intersection") then
		local parts = {}
		for _, item in T:components() do
			if item:is("table") then
				item = (members(item, T))
			end
			table.insert(parts, (__Omit(item, K)))
		end
		return types.intersectionof(table.unpack(parts))
	end
	T = (members(T))
	if not T:is("table") then
		error("Omit<T, K>: expected a table type")
	end
	local result = types.newtable()
	for key, prop in T:properties() do
		if not key:issubtypeof(K) then
			if prop.read then
				result:setreadproperty(key, prop.read)
			end
			if prop.write then
				result:setwriteproperty(key, prop.write)
			end
		end
	end
	return result
end
type function __Readonly(T: type)
	local function method(value: type, class: type): type
		if value:is("intersection") then
			local parts = {}
			for _, item in value:components() do
				table.insert(parts, (method(item, class)))
			end
			return types.intersectionof(table.unpack(parts))
		end
		if not value:is("function") then
			return value
		end
		local readable, parameters = pcall(function()
			return value:parameters()
		end)
		local result = types.copy(value)
		if readable then
			local head = parameters.head or {}
			if head[1] ~= class then
				return value
			end
			head[1] = types.any
			result:setparameters(head, parameters.tail)
			return result
		end
		local head = { types.any }
		local probe = { class }
		for _ = 1, 10 do
			if value:issubtypeof(types.newfunction({
				head = probe,
			}, {
				tail = types.unknown,
			})) then
				result:setparameters(head)
			end
			table.insert(head, types.any)
			table.insert(probe, types.never)
		end
		return result
	end
	local function members(value: type, owner: type?): type
		if not owner and not value:is("class") and not value:is("extern") then
			return value
		end
		local result = if owner then types.copy(value) else types.newtable()
		local class: type? = value
		while class do
			for key, prop in class:properties() do
				if owner or not result:readproperty(key) then
					if prop.read then
						result:setreadproperty(key, (method(prop.read, owner or class)))
					end
					if prop.write then
						result:setwriteproperty(key, (method(prop.write, owner or class)))
					end
				end
			end
			class = if owner then nil else class:readparent()
		end
		return result
	end
	if T:is("intersection") then
		local parts = {}
		for _, item in T:components() do
			if item:is("table") then
				item = (members(item, T))
			end
			table.insert(parts, (__Readonly(item)))
		end
		return types.intersectionof(table.unpack(parts))
	end
	T = (members(T))
	if not T:is("table") then
		return T
	end
	local result = types.copy(T)
	for key, prop in T:properties() do
		local current = prop.read or prop.write
		if current then
			result:setreadproperty(key, current)
			result:setwriteproperty(key, nil)
		end
	end
	return result
end
type function __Partial(T: type)
	local function method(value: type, class: type): type
		if value:is("intersection") then
			local parts = {}
			for _, item in value:components() do
				table.insert(parts, (method(item, class)))
			end
			return types.intersectionof(table.unpack(parts))
		end
		if not value:is("function") then
			return value
		end
		local readable, parameters = pcall(function()
			return value:parameters()
		end)
		local result = types.copy(value)
		if readable then
			local head = parameters.head or {}
			if head[1] ~= class then
				return value
			end
			head[1] = types.any
			result:setparameters(head, parameters.tail)
			return result
		end
		local head = { types.any }
		local probe = { class }
		for _ = 1, 10 do
			if value:issubtypeof(types.newfunction({
				head = probe,
			}, {
				tail = types.unknown,
			})) then
				result:setparameters(head)
			end
			table.insert(head, types.any)
			table.insert(probe, types.never)
		end
		return result
	end
	local function members(value: type, owner: type?): type
		if not owner and not value:is("class") and not value:is("extern") then
			return value
		end
		local result = if owner then types.copy(value) else types.newtable()
		local class: type? = value
		while class do
			for key, prop in class:properties() do
				if owner or not result:readproperty(key) then
					if prop.read then
						result:setreadproperty(key, (method(prop.read, owner or class)))
					end
					if prop.write then
						result:setwriteproperty(key, (method(prop.write, owner or class)))
					end
				end
			end
			class = if owner then nil else class:readparent()
		end
		return result
	end
	if T:is("intersection") then
		local parts = {}
		for _, item in T:components() do
			if item:is("table") then
				item = (members(item, T))
			end
			table.insert(parts, (__Partial(item)))
		end
		return types.intersectionof(table.unpack(parts))
	end
	T = (members(T))
	if not T:is("table") then
		return T
	end
	local result = types.copy(T)
	for key, prop in T:properties() do
		if prop.read then
			result:setreadproperty(key, types.optional(prop.read))
		end
		if prop.write then
			result:setwriteproperty(key, types.optional(prop.write))
		end
	end
	return result
end
type function __Pick(T: type, K: type)
	local function method(value: type, class: type): type
		if value:is("intersection") then
			local parts = {}
			for _, item in value:components() do
				table.insert(parts, (method(item, class)))
			end
			return types.intersectionof(table.unpack(parts))
		end
		if not value:is("function") then
			return value
		end
		local readable, parameters = pcall(function()
			return value:parameters()
		end)
		local result = types.copy(value)
		if readable then
			local head = parameters.head or {}
			if head[1] ~= class then
				return value
			end
			head[1] = types.any
			result:setparameters(head, parameters.tail)
			return result
		end
		local head = { types.any }
		local probe = { class }
		for _ = 1, 10 do
			if value:issubtypeof(types.newfunction({
				head = probe,
			}, {
				tail = types.unknown,
			})) then
				result:setparameters(head)
			end
			table.insert(head, types.any)
			table.insert(probe, types.never)
		end
		return result
	end
	local function members(value: type, owner: type?): type
		if not owner and not value:is("class") and not value:is("extern") then
			return value
		end
		local result = if owner then types.copy(value) else types.newtable()
		local class: type? = value
		while class do
			for key, prop in class:properties() do
				if owner or not result:readproperty(key) then
					if prop.read then
						result:setreadproperty(key, (method(prop.read, owner or class)))
					end
					if prop.write then
						result:setwriteproperty(key, (method(prop.write, owner or class)))
					end
				end
			end
			class = if owner then nil else class:readparent()
		end
		return result
	end
	if T:is("intersection") then
		local parts = {}
		for _, item in T:components() do
			if item:is("table") then
				item = (members(item, T))
			end
			table.insert(parts, (__Pick(item, K)))
		end
		return types.intersectionof(table.unpack(parts))
	end
	T = (members(T))
	if not T:is("table") then
		error("Pick<T, K>: expected a table type")
	end
	local result = types.newtable()
	for key, prop in T:properties() do
		if key:issubtypeof(K) then
			if prop.read then
				result:setreadproperty(key, prop.read)
			end
			if prop.write then
				result:setwriteproperty(key, prop.write)
			end
		end
	end
	return result
end
type function __Required(T: type)
	local function distribute(value: type): { type }
		if value:is("union") then
			return value:components()
		end
		if value:is("never") then
			return {}
		end
		return { value }
	end
	local function join(parts: { type }): type
		if #parts == 0 then
			return types.never
		end
		if #parts == 1 then
			return parts[1]
		end
		return types.unionof(table.unpack(parts))
	end
	local function withoutnil(value: type): type
		local parts = {}
		for _, component in (distribute(value)) do
			if not component:is("nil") then
				table.insert(parts, component)
			end
		end
		return (join(parts))
	end
	local function method(value: type, class: type): type
		if value:is("intersection") then
			local parts = {}
			for _, item in value:components() do
				table.insert(parts, (method(item, class)))
			end
			return types.intersectionof(table.unpack(parts))
		end
		if not value:is("function") then
			return value
		end
		local readable, parameters = pcall(function()
			return value:parameters()
		end)
		local result = types.copy(value)
		if readable then
			local head = parameters.head or {}
			if head[1] ~= class then
				return value
			end
			head[1] = types.any
			result:setparameters(head, parameters.tail)
			return result
		end
		local head = { types.any }
		local probe = { class }
		for _ = 1, 10 do
			if value:issubtypeof(types.newfunction({
				head = probe,
			}, {
				tail = types.unknown,
			})) then
				result:setparameters(head)
			end
			table.insert(head, types.any)
			table.insert(probe, types.never)
		end
		return result
	end
	local function members(value: type, owner: type?): type
		if not owner and not value:is("class") and not value:is("extern") then
			return value
		end
		local result = if owner then types.copy(value) else types.newtable()
		local class: type? = value
		while class do
			for key, prop in class:properties() do
				if owner or not result:readproperty(key) then
					if prop.read then
						result:setreadproperty(key, (method(prop.read, owner or class)))
					end
					if prop.write then
						result:setwriteproperty(key, (method(prop.write, owner or class)))
					end
				end
			end
			class = if owner then nil else class:readparent()
		end
		return result
	end
	if T:is("intersection") then
		local parts = {}
		for _, item in T:components() do
			if item:is("table") then
				item = (members(item, T))
			end
			table.insert(parts, (__Required(item)))
		end
		return types.intersectionof(table.unpack(parts))
	end
	if not T:is("table") then
		return (members(T))
	end
	local result = types.copy(T)
	for key, prop in T:properties() do
		if prop.read then
			result:setreadproperty(key, (withoutnil(prop.read)))
		end
		if prop.write then
			result:setwriteproperty(key, (withoutnil(prop.write)))
		end
	end
	return result
end
type IterableFunction<T> = () -> T
-- Types whose value need not be a table: interfaces over userdata or a function,
-- callables with members, `object`, and types every value satisfies. The calls in
-- `uses` pass such values, so the analyzer rejects a spelling that is too narrow.
-- `tests/analyze.rs` adds calls that must fail to this file.
export type Rig = Part & { Extra: number }
export type DeepRig = Rig & { Deep: string }
export type Slot<T> = Part & { Value: T }
export type NumberSlot = Slot<number> & { Count: number }
export type TaggedPart = Part & { Tag: string }
export type Combined = TaggedPart & { Extra: number }
export type Spot = Vector3 & { Label: string }
export type Link = RBXScriptConnection & { Label: string }
export type Hit = RaycastResult & { Label: string, Note: string }
export type Path_2 = any
export type Callable = ((x: number) -> number) & { tag: number }
export type Dispatcher = ((x: number) -> number) & { [string]: unknown }
export type Marked = ((...any) -> ...any) & { mark: number }
export type Empty = unknown
export type EmptyChild = unknown
export type Keyed = unknown
export type AnyObject = unknown
export type AnyDefined = defined
export type RigAlias = Rig
export type CallableLiteral = ((x: number) -> number) & { tag: number }
export type SymbolCallable = (x: number) -> number
export type OverloadedCallable = ((value: number) -> string) & ((value: string) -> number) & { tag: number }
export type CallableIntersection = ((x: number) -> number) & { tag: number }
-- Its body mentions the interface, and a method takes it as `self`.
export type Chain = Part & {
	next: Chain?,
	links: { Chain },
	follow: (self: Chain, distance: number) -> Chain,
}
export type OmitFolder = __Omit<Folder, "Name">
export type ReadonlyRig = __Readonly<Rig>
export type PartialFolder = __Partial<Folder>
export type PickRig = __Pick<Rig, "Extra" | "Name">
export type RequiredRig = __Required<Rig>
export type ReadonlyVector = __Readonly<Vector3>
export type Unnamed<T> = __Omit<T, "Name">
export type OmitRig = __Omit<Folder, "Name"> & { Extra: number }
local function rig(value: Rig): number
	return value.Extra
end
local function deepRig(value: DeepRig): number
	return value.Extra
end
local function numberSlot(value: NumberSlot, slot: Slot<string>): number
	return value.Value + #slot.Value
end
local function combined(value: Combined): string
	return value.Tag
end
local function datatypes(spot: Spot, link: Link, hit: Hit, path: Path_2): string
	return spot.Label .. link.Label .. hit.Label .. path.Label
end
local function mapped(a: OmitFolder, b: __Readonly<Rig>, c: __Partial<Folder>, d: OmitRig, e: __Omit<Folder, "Name">): number
	return b.Extra + d.Extra
end
local function mappedRigs(a: PickRig, b: __Required<Rig>, c: __Omit<DeepRig, "Name">, d: Unnamed<Folder>, e: __Readonly<Vector3>): number
	return a.Extra + b.Extra + #c.Deep + e.X
end
-- Methods of a mapped type take any `self`.
local function mappedMethods(a: OmitFolder, b: __Omit<DeepRig, "Name">): boolean
	return a:IsA("Folder") and b:IsA("Part")
end
local function chain(value: Chain): number
	local last = value:follow(1).next or value.links[1]
	return last.Position.X
end
local function callable(fn: Callable): number
	return fn(1) + fn.tag
end
local function callables(a: Dispatcher, b: CallableLiteral, c: Marked): number
	return a(1) + b(1) + b.tag + c.mark
end
local function moreCallables(a: OverloadedCallable, b: CallableIntersection): number
	return a("x") + #a(1) + a.tag + b(1) + b.tag
end
local function anyObject(value: unknown): boolean
	return value ~= nil
end
local function globalObject(value: unknown): boolean
	return value ~= nil
end
local function anyDefined(value: defined): boolean
	return value ~= nil
end
local function anyEmpty(value: unknown): boolean
	return value ~= nil
end
local function emptyInterfaces(a: Empty, b: EmptyChild): boolean
	return a == b
end
local function keyed(value: Keyed): boolean
	return value ~= nil
end
local function aliases(a: unknown, b: defined, c: Rig): number
	return if a == b then 0 else c.Extra
end
local function optional(a: Rig?, b: Callable?, c: unknown, d: Empty?): boolean
	return a == nil and b == nil and c == nil and d == nil
end
local function maybe(a: Rig?, b: Callable?, c: unknown, d: Empty?): boolean
	return a == nil and b == nil and c == nil and d == nil
end
local function unions(a: Rig | { x: number }, b: Callable | { x: number }, c: string | defined): boolean
	return a ~= nil and b ~= nil and c ~= nil
end
local function arrays(a: { Rig }, b: { Callable }, c: { unknown }, d: { Empty }): number
	return #a + #b + #c + #d
end
local function fields(holder: { a: Rig, b: Callable, c: unknown, d: Empty, e: Rig? }): number
	return holder.a.Extra + holder.b(1)
end
local function constrained<T, U>(value: T, other: U): T
	return if other == nil then value else value
end
local function returnsRig(value: DeepRig): Rig
	return value
end
local function returnsObject(value: () -> number): unknown
	return value
end
local function returnsDefined(): defined
	return 5
end
-- Controls: these values are tables or plain functions and keep their types.
export type Plain = { a: number }
export type PlainChild = { b: string, a: number }
export type Group = { Retries: number, mask: number, name: string }
export type Agent = {
	Label: string,
	AgentRadius: number?,
	AgentHeight: number?,
	AgentCanJump: boolean?,
	AgentCanClimb: boolean?,
	WaypointSpacing: number?,
	Costs: any,
}
-- A brand that is not from Roblox, and a `Pick` that has no member to show its source.
export type Picked = __Pick<Folder, "Name">
export type Branded = { _nominal_Branded: "Branded", a: number }
export type Mixed = Folder & Plain
export type Overloaded = ((value: number) -> string) & ((value: string) -> number)
export type Counter = { count: number }
local Counter = setmetatable({}, {
	__tostring = function()
		return "Counter"
	end,
})
do
	Counter.__index = Counter
	function Counter.new(count: number): Counter
		local self = (setmetatable({}, Counter) :: any) :: Counter
		return Counter.constructor(self, count) or self
	end
	function Counter.constructor(self: Counter, count: number)
		self.count = count
	end
end
local function plain(a: Plain, b: PlainChild, c: Group, d: Agent): number
	return a.a + b.a + c.Retries + #d.Label
end
local function plainCallables(a: (x: number) -> number, b: Overloaded): number
	return a(1) + b("x")
end
local function mappedTables(a: Picked, b: Branded, c: { read _nominal_Branded: "Branded", read a: number }): number
	return b.a + c.a
end
-- A symbol key does not make the value a table.
local function symbolCallables(a: IterableFunction<number>, b: SymbolCallable): number
	return a() + b(1)
end
local function collections(a: { Plain }, b: { [string]: Plain }, c: Counter): number
	local _exp = #a
	-- ▼ ReadonlyMap.size ▼
	local _size = 0
	for _ in b do
		_size += 1
	end
	-- ▲ ReadonlyMap.size ▲
	return _exp + _size + c.count
end
-- A member that accepts every object adds nothing to an intersection of tables.
local function intersections(a: Plain, b: Plain, c: Plain, d: Plain & { c: number }): number
	return a.a + b.a + c.a + d.a + d.c
end
local function opaqueIntersections(a: Rig & { x: number }, b: Callable & { x: number }): number
	return a.x + b.x
end
export type function Named(T: type)
	if not T:is("table") then
		return T
	end
	local result = types.copy(T)
	for key, prop in T:properties() do
		if prop.read then
			local member = prop.read
			local member_2 = types.unknown
			local member_3 = types.unknown
			result:setreadproperty(key, types.newtable({
				[types.singleton("value")] = member,
				[types.singleton("owner")] = member_2,
				[types.singleton("tag")] = member_3,
			}))
		end
		if prop.write then
			local member_4 = prop.write
			local member_5 = types.unknown
			local member_6 = types.unknown
			result:setwriteproperty(key, types.newtable({
				[types.singleton("value")] = member_4,
				[types.singleton("owner")] = member_5,
				[types.singleton("tag")] = member_6,
			}))
		end
	end
	return result
end
export type function OnlyObjects(T: type)
	local function distribute(value: type): { type }
		if value:is("union") then
			return value:components()
		end
		if value:is("never") then
			return {}
		end
		return { value }
	end
	local function join(parts: { type }): type
		if #parts == 0 then
			return types.never
		end
		if #parts == 1 then
			return parts[1]
		end
		return types.unionof(table.unpack(parts))
	end
	local parts = {}
	for _, item in (distribute(T)) do
		if item:issubtypeof(types.newtable(nil, {
			index = types.any,
			readresult = types.any,
			writeresult = types.any,
		})) then
			table.insert(parts, item)
		else
			table.insert(parts, types.never)
		end
	end
	return (join(parts))
end
export type function Present(T: type)
	local function distribute(value: type): { type }
		if value:is("union") then
			return value:components()
		end
		if value:is("never") then
			return {}
		end
		return { value }
	end
	local function join(parts: { type }): type
		if #parts == 0 then
			return types.never
		end
		if #parts == 1 then
			return parts[1]
		end
		return types.unionof(table.unpack(parts))
	end
	local function withoutnil(value: type): type
		local parts = {}
		for _, component in (distribute(value)) do
			if not component:is("nil") then
				table.insert(parts, component)
			end
		end
		return (join(parts))
	end
	if not T:is("table") then
		return T
	end
	local result = types.copy(T)
	for key, prop in T:properties() do
		if prop.read then
			result:setreadproperty(key, (withoutnil(prop.read)))
		end
		if prop.write then
			result:setwriteproperty(key, (withoutnil(prop.write)))
		end
	end
	return result
end
-- The members of a mapped type are not known while its parameter is free.
export type StrictOmit<T, K> = any
export type StrictPartial<T> = __Partial<T>
local function genericMapped<T>(a: { a: index<T, "a">, b: index<T, "b"> }, b: { read a: index<T, "a">?, read b: index<T, "b">? }, c: StrictOmit<T, "a">, d: __Partial<T>): unknown
	return { a.a, b.a, c.b, d }
end
local function pickSome<T, K>(value: any): StrictOmit<T, K>
	return value
end
-- A method of the interface itself takes any `self` after a helper too.
export type Walker = Folder & {
	go: (self: Walker, distance: number) -> (),
	follow: (self: Walker, target: Walker) -> Walker,
	onStop: (reason: string) -> (),
	Next: Walker?,
}
local function mappedOwnMethods(a: __Omit<Walker, "Name">, b: __Partial<Walker>, c: __Readonly<Walker>, d: Walker): ()
	a:go(1)
	a.onStop("end")
	c:go(2)
	c:follow(d):go(3)
end
-- Luau cannot read an index signature through an intersection with a class.
export type Bag = any
local function bag(value: Bag): unknown
	return value.anything
end
export type Values = {
	rig: Rig,
	deepRig: DeepRig,
	call: Callable,
	calls: OverloadedCallable,
	folder: Folder,
	omitRig: OmitRig,
}
local function uses(part: Part, handler: () -> number, values: Values): ()
	local aRig = values.rig
	local aDeepRig = values.deepRig
	local call = values.call
	local folder = values.folder
	rig(aRig)
	rig(aDeepRig)
	deepRig(aDeepRig)
	optional(aRig, nil, handler, 5)
	optional(nil, call)
	optional()
	mapped(folder, aRig, folder, values.omitRig, folder)
	mappedRigs(aRig, aRig, aDeepRig, folder, Vector3.new())
	mappedMethods(folder, aDeepRig)
	callable(call)
	moreCallables(values.calls, call)
	anyObject(handler)
	anyObject(part)
	anyObject({
		a = 1,
	})
	anyObject({ 1 })
	globalObject(handler)
	anyDefined(5)
	anyDefined("text")
	anyDefined(part)
	anyDefined(handler)
	anyEmpty(true)
	emptyInterfaces(5, handler)
	emptyInterfaces(part, "text")
	keyed(part)
	aliases(handler, 5, aRig)
	maybe(aRig, nil, part, "text")
	unions({
		x = 1,
	}, {
		x = 1,
	}, 5)
	unions(aRig, call, part)
	arrays({ aRig }, {}, { handler, part }, { 5, "text" })
	fields({
		a = aRig,
		b = call,
		c = handler,
		d = 5,
	})
	constrained(handler, aRig)
	plain({
		a = 1,
	}, {
		a = 1,
		b = "x",
	}, {
		name = "x",
		mask = 1,
		Retries = 1,
	}, {
		Label = "x",
	})
	symbolCallables(handler, function(x: number): number
		return x
	end)
	intersections({
		a = 1,
	}, {
		a = 1,
	}, {
		a = 1,
	}, {
		a = 1,
		c = 1,
	})
end
local function named(value: () -> number): Named<{ a: number }>
	return {
		a = {
			value = 1,
			owner = value,
			tag = 5,
		},
	}
end
local function onlyObjects(value: Plain): Plain
	return value
end
local function present(value: { a: number? }): Present<{ a: number? }>
	local _object = {}
	local _condition = value.a
	if _condition == nil then
		_condition = 1
	end
	local _condition = _condition :: number
	_object.a = _condition
	return _object
end
-- Declared values keep these free of runtime code: spellings next to a member
-- that every object satisfies.
export type EmptyBrand = string
return {
	rig = rig,
	deepRig = deepRig,
	numberSlot = numberSlot,
	combined = combined,
	datatypes = datatypes,
	mapped = mapped,
	mappedRigs = mappedRigs,
	mappedMethods = mappedMethods,
	chain = chain,
	callable = callable,
	callables = callables,
	moreCallables = moreCallables,
	anyObject = anyObject,
	globalObject = globalObject,
	anyDefined = anyDefined,
	anyEmpty = anyEmpty,
	emptyInterfaces = emptyInterfaces,
	keyed = keyed,
	aliases = aliases,
	optional = optional,
	maybe = maybe,
	unions = unions,
	arrays = arrays,
	fields = fields,
	constrained = constrained,
	returnsRig = returnsRig,
	returnsObject = returnsObject,
	returnsDefined = returnsDefined,
	plain = plain,
	plainCallables = plainCallables,
	mappedTables = mappedTables,
	symbolCallables = symbolCallables,
	collections = collections,
	intersections = intersections,
	opaqueIntersections = opaqueIntersections,
	genericMapped = genericMapped,
	pickSome = pickSome,
	mappedOwnMethods = mappedOwnMethods,
	bag = bag,
	uses = uses,
	named = named,
	onlyObjects = onlyObjects,
	present = present,
	Counter = Counter,
}
