-- Compiled with sloptor
-- A call to a `private` method names the class and passes the typed receiver.
export type Counter<T> = {
	count: number,
	merge: (self: Counter<T>, other: Counter<T>, value: T) -> number,
	increment: (self: Counter<T>, by: number) -> number,
	pair: (self: Counter<T>, value: T) -> (number, T),
}
local Counter = setmetatable({}, {
	__tostring = function()
		return "Counter"
	end,
})
do
	Counter.__index = Counter
	function Counter.new<T>(): Counter<T>
		local self = (setmetatable({}, Counter) :: any) :: Counter<T>
		return Counter.constructor(self) or self
	end
	function Counter.constructor<T>(self: Counter<T>)
		self.count = 0
	end
	function Counter.bump(self: typeof(Counter)): number
		return Counter.add(self, 1) + Counter.add(Counter, 2)
	end
	function Counter.merge<T>(self: Counter<T>, other: Counter<T>, value: T): number
		local size, last = Counter.pair(self, value)
		print(size, last)
		return Counter.increment(self, 1) + Counter.increment(other, 2)
	end
	function Counter.add(self: typeof(Counter), by: number): number
		self.total += by
		return self.total
	end
	function Counter.increment<T>(self: Counter<T>, by: number): number
		self.count += by
		return self.count
	end
	function Counter.pair<T>(self: Counter<T>, value: T): (number, T)
		return self.count, value
	end
	Counter.total = 0
end
return {
	Counter = Counter,
}
