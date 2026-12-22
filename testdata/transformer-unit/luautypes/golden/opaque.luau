-- Compiled with sloptor v3.0.3
type defined = any
type IterableFunction<T> = () -> T
-- Types whose value need not be a table: interfaces over userdata or a function,
-- callables with members, `object`, and types every value satisfies. The calls in
-- `uses` pass such values, so the analyzer rejects a spelling that is too narrow.
export type Rig = any
export type DeepRig = any
export type Slot<T> = any
export type NumberSlot = any
export type TaggedPart = any
export type Combined = any
export type Spot = any
export type Link = any
export type Hit = any
export type Path_2 = any
export type Callable = any
export type Dispatcher = any
export type Marked = any
export type Empty = any
export type EmptyChild = any
export type Keyed = any
export type AnyObject = any
export type AnyDefined = defined
export type RigAlias = Rig
export type CallableLiteral = any
export type SymbolCallable = (x: number) -> number
export type OmitFolder = any
export type ReadonlyRig = any
export type PartialFolder = any
export type OmitRig = any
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
local function mapped(a: OmitFolder, b: any, c: any, d: OmitRig, e: any): number
	return b.Extra + d.Extra
end
local function callable(fn: Callable): number
	return fn(1) + fn.tag
end
local function callables(a: Dispatcher, b: CallableLiteral, c: Marked): number
	return a(1) + b(1) + b.tag + c.mark
end
local function anyObject(value: any): boolean
	return value ~= nil
end
local function globalObject(value: any): boolean
	return value ~= nil
end
local function anyDefined(value: defined): boolean
	return value ~= nil
end
local function anyEmpty(value: any): boolean
	return value ~= nil
end
local function emptyInterfaces(a: Empty, b: EmptyChild): boolean
	return a == b
end
local function keyed(value: Keyed): boolean
	return value ~= nil
end
local function aliases(a: any, b: defined, c: Rig): number
	return if a == b then 0 else c.Extra
end
local function optional(a: Rig?, b: Callable?, c: any, d: Empty?): boolean
	return a == nil and b == nil and c == nil and d == nil
end
local function maybe(a: Rig?, b: Callable?, c: any, d: Empty?): boolean
	return a == nil and b == nil and c == nil and d == nil
end
local function unions(a: Rig | { x: number }, b: Callable | { x: number }, c: string | defined): boolean
	return a ~= nil and b ~= nil and c ~= nil
end
local function arrays(a: { Rig }, b: { Callable }, c: { any }, d: { Empty }): number
	return #a + #b + #c + #d
end
local function fields(holder: { a: Rig, b: Callable, c: any, d: Empty, e: Rig? }): number
	return holder.a.Extra + holder.b(1)
end
local function constrained<T, U>(value: T, other: U): T
	return if other == nil then value else value
end
local function returnsRig(value: Part): Rig
	return value
end
local function returnsObject(value: () -> number): any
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
-- A `Pick` without the marker member, and a brand that is not from Roblox.
export type Picked = { Name: string }
export type Branded = { _nominal_Branded: "Branded", a: number }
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
local function opaqueIntersections(a: any, b: any): number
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
			local member_2 = types.any
			local member_3 = types.any
			result:setreadproperty(key, types.newtable({
				[types.singleton("value")] = member,
				[types.singleton("owner")] = member_2,
				[types.singleton("tag")] = member_3,
			}))
		end
		if prop.write then
			local member_4 = prop.write
			local member_5 = types.any
			local member_6 = types.any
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
local function uses(part: Part, handler: () -> number): ()
	rig(part)
	deepRig(part)
	optional(part, nil, handler, 5)
	optional()
	mapped(part, part, part, part, part)
	callable(handler)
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
	aliases(handler, 5, part)
	maybe(part, nil, part, "text")
	unions({
		x = 1,
	}, {
		x = 1,
	}, 5)
	arrays({ part }, {}, { handler, part }, { 5, "text" })
	fields({
		a = part,
		b = handler,
		c = handler,
		d = 5,
	})
	constrained(handler, part)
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
	callable = callable,
	callables = callables,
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
	uses = uses,
	named = named,
	onlyObjects = onlyObjects,
	present = present,
	Counter = Counter,
}
